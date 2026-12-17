# kaki-bukit against CYCLUS + CYCAMORE built at the pinned commits

> Research, education and V&V only. Not for nuclear facility operation,
> reactor control, licensing or safety-critical decisions (`RESPONSIBLE_USE.md`).
> AI-assisted draft: unreviewed by a human.

Recorded 2026-12-01 (issues #2003–#2017, parent #1432 / #1336). Index of
every code-to-code comparison of this crate against upstream; each entry's
own file holds its predictions (written before the runs), methodology,
per-case table and findings, and its test's `//!` comment repeats the
results where a reader meets the test.

## Reference

CYCLUS `d4faab7` and CYCAMORE `fee8c80` (the commits the port translates),
built from source with `build_pinned.sh` (the default build, no Coin-OR).
GrowthRegion and ManagerInst need Coin-OR Cbc: a second build of the same
commits with `-DDEFAULT_ALLOW_MILPS=TRUE`, recorded in
`build_pinned_milps.sh`. ~~(a cleaned-up transcript, **not re-run end to end**)~~
**CORRECTED 2026-12-01:** both scripts were re-run end to end in a fresh
work directory (below).
Each deck runs through `run_cyclus.sh`, which dumps every transaction with
commodity, quantity and the transacted resource's mass fractions, all with
SQLite's `%!.17g` (round-trips binary64; `%.17g` does not, see the gh:#1431
README's correction). Comparison: `tests/common/cycamore_diff.rs`, rows
sorted by (time, sender, receiver, commodity, quantity), quantity and every
mass fraction bit for bit.

## Archetype and kernel-through-binary differentials

Deck counts below are counted from `inputs/<dir>/`; the row and event
counts and every caveat are in the linked file.

| dir | decks | file | outcome |
|---|---|---|---|
| `source_sink` | 5 | `tests/cycamore_differential_source_sink.rs` | all bit-identical; found the recipe-less Sink's U-238 request defect (fixed) |
| `reactor` | 16 | `reactor.md` | all bit-identical, incl. reactor events, power, side products; negative control fails 4 decks |
| `reactor_deployed` | 4 | `reactor_deployed.md` | all bit-identical; found that a deployed Reactor ignored its kernel lifetime (fixed) |
| `enrichment` | 16 | `enrichment.md` | all bit-identical; two decks changed after upstream gave different row counts on identical reruns (heap-address bid order); e09's last bit varies between upstream reruns |
| `fuelfab` | 21 | `fuelfab.md` | 20 bit-identical, 1 fails at the same step in both |
| `separations` | 20 | `separations.md` | bit-identical wherever row-for-row comparison is meaningful; 2 steps split differently by upstream's heap-address bid order (totals checked); s17's upstream failure depends on that order |
| `storage` | 18 | `storage.md` | all bit-identical (both buy/sell policies) |
| `storage_random` | 18 | `storage_random.md` | all bit-identical (random buy-policy modes through the ported RNG) |
| `mixer` | 10 | `mixer.md` | all bit-identical |
| `conversion` | 9 | `conversion.md` | 8 bit-identical, 1 fails the same way in both |
| `packaging` | 21 | `packaging.md` | p01–p19 bit-identical or refused by both; p20 (17/20) and p21 (28/30), the `normal` strategy, differ by ≤9.0e-16 relative on 5 rows: **cause proven** (upstream's heap-address arc order; p21 by replaying CYCLUS's 25 rows bit for bit in its recorded order); round-off under the 1e-9 rule, **~~flagged for the maintainer~~** accepted by the maintainer 2026-12-01 (gh:#1614: "1614 ok") |
| `tiny_trades` | 5 | `tiny_trades.md` | all bit-identical; negative control fails 3 |
| `deployinst` | 17 | `deployinst.md` | every deck that runs bit-identical; the others fail the same way in both |
| `managerinst` | 9 | `managerinst.md` | same |
| `growthregion` | 13 | `growthregion.md` | same except **g07**: two equally cheap build plans, Cbc picks one, the port the other (asserted both ways) |

## Kernel differentials (C++ harnesses on libcyclus at the pin)

| dir | scope |
|---|---|
| `../cyclus_exchange_differential/` | `cyc_limits`, exchange graph, greedy solver, preconditioner, translation; three port defects found and fixed |
| `../cyclus_kernel_differential/` | nucname, Composition, comp_math, Material, Product, ResBuf, MatQuery, Position, symbolic functions, Commodity, TotalInvTracker, decay, Squash, commodity_recipe_context, tracked-material decay modes; five port defects found and fixed |
| `../cyclus_random_differential/` | `mt19937` and every Boost distribution CYCLUS wraps (Boost 1.85, as linked by the pinned build) |
| `../cyclus_differential_gh1431/` | the earlier 1.6.0-binary record (Source/Sink, enrichment kernels, KahanSum, decay) |

## Reproducing the references (2026-12-01)

`build_pinned.sh` then `build_pinned_milps.sh`, from scratch in an empty
work directory: both exit 0 (6.5 and 6.2 min on 4 cores). Every deck was
re-run on the new builds into a scratch copy and compared with the committed
`cyclus_output/` (sorted rows): **362 of 368 tables identical**; the 16
expected failures fail again. The other 6 (`conversion/c03`, `c09`,
`packaging/p20`, `p21`, `separations/s09`, `s13`) keep every per-step total
per (time, sender, receiver, commodity) (p21 within 1.8e-16) but split or
order rows differently: these decks depend on heap-address order, so
**upstream itself varies between builds** (s13 has 36 rows in the committed
run and 37 in the rebuild, which is what the port produces).

**Caveat for whoever regenerates the references:** five tests
(`c09_competing_sources`, `p20_source_normal`, `p21_storage_normal`,
`s09_custom_leftover_commodity`, `s13_several_sinks_on_one_stream`) assert
details of the committed run's heap order and **fail against a fresh
build's tables** (checked by swapping the six new tables in and restoring
them). That is not a port regression. Before regenerating, either keep
these six tables or make those tests compare at the level that is
meaningful there (per-step totals and compositions); tracked in #2018.

## What is not compared, and why

- `ProgSolver` / `ProgTranslator` (Coin-OR MILP exchange): not ported (#2015).
- Output databases, XML loading, dynamic modules, Python: infrastructure,
  replaced by the Rust API (crate `README.md`, "Scope").
- Upstream behaviour that depends on heap addresses (`std::set<Bid*>`,
  `std::map<Trader*, …>`, arc maps keyed by pointers) has no meaningful
  reference: where it decides a tie, the tests compare totals or replay
  upstream's observed order, and each such case is listed in its file.
- Seed 0 ("seed from the clock") in the RNG: no clock in a `no_std` crate.
- PETIR's libm differs from glibc in the last bit for a small fraction of
  arguments; where that reaches a compared value (Position distance,
  exponential symbolic functions) it is listed in the kernel README; ~~for the
  maintainer's review under the 1e-9 round-off rule~~ accepted by the maintainer 2026-12-01 (gh:#1614: "1614 ok").
