# Greedy vs MILP exchange solver in CYCLUS: predictions (gh:#2015 step 1)

> Research, education and V&V only (`RESPONSIBLE_USE.md`). AI-assisted, unreviewed.

Written 2026-12-01 before any run. Purpose: decide whether porting
`ProgSolver` (Coin-OR Cbc MILP) is worth it, by measuring how far CYCLUS's
greedy solver (the default, and the one kaki-bukit ports bit for bit) is
from CYCLUS's own MILP solution on the 202 archetype decks already in
`../cycamore_differential/inputs/`. **No port is involved: both runs are
upstream CYCLUS** (d4faab7 + fee8c80 built with `-DDEFAULT_ALLOW_MILPS=TRUE`,
`../cycamore_differential/build_pinned_milps.sh`). The decks are unchanged
except for `<solver><config><coin-or/></config></solver>` in `<control>`.

Upstream reading (`prog_translator.cc`): the MILP minimises the sum of
arc costs (cost = 1/preference, scaled) plus a large penalty on faux arcs
that represent unmet request demand; exclusive bids/requests become binary
variables. So the MILP maximises matched mass first and preference second.

## Predictions

1. **Most decks identical, transaction for transaction.** One supplier per
   commodity, or supply exceeding demand, has a unique optimum that greedy
   also finds. Expect roughly 80-90 % of the decks.
2. **Differences concentrate in competing decks**: several suppliers and
   requesters on one commodity with capacity binding and unequal
   preferences (source_sink c2b/c2c, reactor r12/r13, enrichment e07/e12,
   fuelfab c17, separations s12/s13, storage and mixer competing cases,
   deployinst/growthregion decks where several facilities compete).
3. **Per-step matched mass: MILP >= greedy** wherever they differ in
   total, because unmet demand is penalised; greedy can strand capacity by
   filling a high-preference request from the "wrong" supplier.
4. **Some differences are ties, not gaps**: equal-preference decks (c2a,
   r13, ties noted in the archetype md files) may route differently with
   the same matched mass.
5. **Run time**: decks with exclusive bids (Reactor assemblies) become MILPs
   with binaries and run slower; no deck should time out at Cbc's default.
6. **Some decks may behave differently for reasons other than the
   solver**: random-mode Storage decks draw the same stream (the solver
   draws no random numbers), so they should be comparable; decks that fail
   under greedy should fail the same way under the MILP.

## Metric

Per deck: (a) transaction tables identical after sorting? (b) total mass
traded over the run, greedy vs MILP, relative difference; (c) the number
of time steps whose matched mass differs; (d) wall time of each run.
