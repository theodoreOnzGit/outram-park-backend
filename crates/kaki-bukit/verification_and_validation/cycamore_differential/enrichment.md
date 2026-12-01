# CYCAMORE `Enrichment` differential (gh:#2007)

Port: `src/agents/enrichment.rs`, translated from cycamore `fee8c80`
`src/enrichment.{h,cc}` over cyclus `d4faab7`. Test:
`tests/cycamore_differential_enrichment.rs`. Decks: `inputs/enrichment/*.xml`,
written by `make_enrichment_inputs.sh`.

## Predictions (written 2026-12-01, before any case was run)

Atomic masses: the port is given PyNE's values for U-234/235/236/238 and O-16
from the pinned build's `share/cyclus/cyclus_nuc_data.h5`, table
`/atomic_mass` (dumped with `h5dump -m %.17g`), the file `run_cyclus.sh`
points `CYCLUS_NUC_DATA` at. With those, every case is predicted
**bit-identical in quantity and composition**, unless one of the risks below
bites; each risk is named with the case expected to expose it.

### Risks found by reading upstream before running anything

1. **Fractions are `x * (1/sum)`, not `x / sum`.** Upstream
   `MatQuery::mass_frac`/`atom_frac` copy the map, `compmath::Normalize` it
   (multiply by `1/sum`, skipped when `sum == 1`) and index. The port's
   `Composition::{mass_frac, atom_frac}` divided by the sum. The two differ in
   the last bit for some inputs, and `UraniumAssayMass`, `ValidReq`, `Offer_`
   and both converters sit on them. Predicted to show in any case whose
   product composition comes from `Offer_` (all product rows) unless fixed;
   it will be fixed in the port before running, since upstream is the
   specification, and the fix recorded here.
2. **`ExtractComp`'s default threshold is `eps_rsrc()` = 1e-6**, not the
   port's `DEFAULT_THRESHOLD` = 1e-14 (whose doc claims it is upstream's
   default; there is no `kDefaultThreshold` at `d4faab7`). Enrichment calls
   `ExtractComp(qty, comp)` with the default. Predicted to matter only when a
   remainder holds < 1e-6 kg of some nuclide: possibly e10 (U-234 trace in
   small batches). Fixed before running.
3. **Composition identity.** Upstream `Absorb`/`ExtractComp` recompute the
   blended composition when the two `Composition::Ptr`s differ *as pointers*;
   the port compares by value. Two tails pieces made in identical steps are
   value-equal but distinct pointers, so upstream re-normalises and re-adds
   them and the port does not. When both quantities are equal the recompute
   is an exact doubling and changes no bit; when they differ it can move a
   mass fraction by an ulp. Exposed by tails trades that squash pieces from
   different steps: e05, e10, e16, e11 (stage-2 feed). Predicted: **may**
   produce last-bit composition differences on tails rows; not fixed in
   advance (a kernel-wide change), investigated if it bites.
4. **`AdjustMatlPrefs` ties.** Upstream sorts the feed bids with `std::sort`
   and a `<=` comparator over a `std::map<Bid*, double>` (pointer order).
   With distinct U-235 fractions the result is order-independent; with ties
   it depends on heap addresses. The decks avoid ties (e08/e09 have three
   different feed assays); the port reproduces libstdc++'s insertion sort on
   bid-creation order and documents the tie case as not comparable.
5. **The kernel has no preference-adjustment phase.** CYCLUS's
   `ResourceExchange::AdjustAll` lets each requester rewrite its arc
   preferences after bidding; the port's `Simulation` goes straight from bids
   to translation. Added as a minimal kernel extension (a default-no-op
   `Facility::adjust_matl_prefs` and a per-bid preference override in
   `ExchangeContext`). Without it e08 would trade with the U-238 source.

### Per case

| Case | Exercises | Predicted outcome |
|---|---|---|
| e01_basic | defaults (tails 0.003, unlimited SWU and feed inventory), Source -> Enrichment -> Sink | t0: Source sends 1000 kg natu (request is 1e299 kg, Source throughput binds); no product (empty inventory at bid time). t1..t5: 50 kg leu45 per step, 1000 kg natu per step. Bit-identical. |
| e02_swu_limited | `swu_capacity` 200 | product per step below 50 kg, set by SWU (~6.3 SWU/kg at 4.5 %/0.3 % -> ~31 kg). Bit-identical. |
| e03_feed_inventory_cap | `max_feed_inventory` 300 | t0 feed 300; product per step ~29 kg, set by the natu constraint; refill = what was used. Bit-identical. |
| e04_initial_feed_only | `initial_feed`, no feed supplier | 30 kg/step until inventory runs out (~1000/10.2 kg feed per kg -> ~98 kg product total: 3 full steps, one partial), the partial step taking the `AlmostEq(feed_req, inventory)` squash branch; nothing after. Bit-identical. |
| e05_tails_trade | `tails_assay` 0.0025, `initial_tails` 500 (atom-basis tails comp), tails sold to a Sink | tails rows of 120 kg/step popped front-first (initial tails first); quantities bit-identical; compositions bit-identical unless risk 3. |
| e06_max_enrich | `max_enrich` 0.05 with requests at 4.5 %, 5 % (AlmostEq boundary), 10 % | K45 and K50 served, K10 never. Bit-identical. |
| e07_multi_requesters_swu | three requesters (3 % atom, 4.5 % mass, 20 % mass), `swu_capacity` 500 | SWU binds; greedy solver fills in request order, so some requests are partial or empty each step. Bit-identical. |
| e08_order_prefs_on | three feed sources (0.9 %, 0.711 %, 0 % U-235), `max_feed_inventory` 150 | preferences 3/2/-1: the 0.9 % source first (100 kg), natu next; the U-238 source never trades. Bit-identical. |
| e09_order_prefs_off | same, `order_prefs` false | every arc at preference 1; the U-238 source can trade (throughput 20). Bit-identical. |
| e10_oxide_feed | feed with U-234 and O-16 | product carries U-235/U-238 only; U-234 and O-16 go to tails; tails sold. Bit-identical unless risks 2/3. |
| e11_chain_two_stage | E1 tails -> E2 feed (tails 0.001) -> natu-grade product; three Sinks | E1 sells tails pieces to E2 (pref ordering on one bidder), E2 enriches 0.3 % to 0.711 %. Bit-identical unless risk 3. |
| e12_two_enrichers | two Enrichment facilities competing for one request | both bid; the solver takes from the first-listed bid up to its SWU limit, then the other. Bit-identical. |
| e13_invalid_requests | product request with no recipe (no U-238 -> `ValidReq` false), product request below tails assay, tails request with no recipe | only the tails request is served. Bit-identical. |
| e14_source_throughput_limited | feed supply 200/step, demand 100/step | product limited by inventory each step; inventory carry-over. Bit-identical. |
| e15_atom_basis | atom-basis feed and product recipes, tails 0.002 | mass/atom conversion through PyNE masses. Bit-identical. |
| e16_partial_tails | tails Sink with capacity 7.3 and max inventory 30 | tails pieces split by `Pop`; tails trades stop once the Sink is full. Bit-identical unless risk 3. |

An extra table, `Enrichments` (time, prototype, natural-uranium feed and SWU
per enrichment, `%.17g`), is dumped by `run_enrichment_extra.sh` and compared
bit for bit as well: it checks the SWU and feed arithmetic directly, not only
through the product quantities. Predicted identical wherever the
transactions are.

## Results

Filled in after the run; see below.
