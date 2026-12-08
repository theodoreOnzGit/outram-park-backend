# Greedy vs MILP exchange solver in CYCLUS (gh:#2015, step 1)

> Research, education and V&V only (`RESPONSIBLE_USE.md`). AI-assisted, unreviewed.

Run 2026-12-01. Predictions: `PREDICTIONS.md` (committed first, 24fb73109).
Both runs are **upstream CYCLUS d4faab7 + CYCAMORE fee8c80** built with
Coin-OR (`../cycamore_differential/build_pinned_milps.sh`); no kaki-bukit
code is involved. `run_compare.sh` runs each of the 202 decks in
`../cycamore_differential/inputs/` as written (greedy, the default) and with
`<solver><config><coin-or/></config></solver>` added to `<control>`, and
compares the sorted transaction tables (`results.csv`; differing tables in
`diffs/`).

## Results

| outcome | decks |
|---|---|
| identical transaction tables | 168 |
| differ | 18 |
| fail the same way under both solvers | 16 |
| total | 202 |

Run time: greedy 38.7 s, MILP 28.7 s over all decks (process start-up
dominates; no deck is slow under either).

Differing decks, by cause:

| cause | decks | matched mass, MILP vs greedy |
|---|---|---|
| **MILP ignores bid sizes** (below), surfacing through packaging | packaging p01, p02, p05–p11, p16, p18–p21 (14) | −14 % to −100 % |
| same total, different routing or row split (ties; heap-address order; bulk/blend order) | fuelfab c05, c08; growthregion g01, g13; reactor r05, r13, r14; separations s09, s11, s12; source_sink c2a; storage s05, s06, s15; tiny_trades t1 | 0 (g13 −1.6e-16, t1 +1.1e-7 relative) |
| equal-preference tie in feed choice, then the runs diverge | enrichment e09 (order_prefs off), e12 | −16 %, −0.29 % |
| different random-mode Storage interleaving after a routing change | storage_random r17 | −2.0 % |
| MILP trades more | fuelfab c18 | +0.67 % |

### Finding: upstream's MILP route does not bound an arc by the bid's size

`prog_translator.cc` (`XlateGrp_`) sets a column's upper bound only on the
request side, to the request node's quantity
(`col_ubs[arc_id] = ... std::min(nodes[i]->qty, inf)` inside `if (request)`);
the supply-side node quantity (the bid's offer) is never used. The greedy
solver bounds each match by both nodes' quantities. So the MILP may put a
whole request on one bid. With packaging, Source and the sell policy then
package that trade and ship only its first package (upstream behaviour,
`packaging.md`): in p01 greedy ships 4 × 7.7 + 2.5 = 33.3 kg per step, the
MILP one 7.7 kg package; with a transport-unit limit (p06–p09) an oversized
trade ships nothing. This is read from the source and matches every
packaging deck's numbers; it was **not** confirmed by instrumenting Cbc's
solution. Unpackaged decks hide it because a supplier fills an oversized
trade from its inventory.

### Predictions

1. Most identical: **met** (168/186 that run, 90 %).
2. Differences in competing decks: **partly**: competing decks did differ,
   but most by routing only, and packaging dominated.
3. MILP matches at least as much mass: **missed**: true only for fuelfab
   c18; the packaging decks lose up to all their mass under the MILP
   (finding above), and e09/e12/r17 lose mass after a tie is broken the
   other way.
4. Some differences are ties: **met**.
5. No time-outs, exclusive decks slower: **met for time-outs; slower not
   observed** at this scale.
6. Failing decks fail under both: **met** (16).

## Consequence for #2015

On these decks greedy (which kaki-bukit ports bit for bit) and CYCLUS's
MILP agree on 90 %. Where they differ, the MILP is better in one deck
(+0.67 %), equal-valued in most, and in the packaging decks wrong because
of the bid-size gap above. That is weak support for porting a MILP solver
(a `no_std` simplex and branch-and-bound in PETIR plus `prog_translator`),
and if it is ported, the bid-size bound should be raised upstream first
or the port would have to copy the defect.
