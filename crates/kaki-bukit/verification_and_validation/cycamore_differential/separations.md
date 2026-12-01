# CYCAMORE `Separations` differential (gh:#2009)

> AI-assisted draft, research/education/V&V only (see `RESPONSIBLE_USE.md`).
> Not for facility operation, safeguards or licensing work.

Port: `crates/kaki-bukit/src/agents/separations.rs`, translated from
CYCAMORE `src/separations.{h,cc}` at `fee8c80`. Reference: CYCLUS `d4faab7` +
CYCAMORE `fee8c80` built from source (`build_pinned.sh`). Decks:
`inputs/separations/s01..s19.xml`. Test:
`crates/kaki-bukit/tests/cycamore_differential_separations.rs`.

## Predictions (written 2026-12-01, BEFORE any deck was run)

Common to every case: two recipes in **mass** basis (`spent`: U235 0.8,
U238 93.5, Pu239 0.6, Pu240 0.25, Pu241 0.1, Am241 0.05, Cs137 0.2, Sr90 0.1;
`spent2`: U235 1.5, U238 92, Pu239 1.0, Am241 0.2, Cs137 0.4), so atomic masses
cannot enter any recorded number. Phase order is Tick → exchange → Tock, so a
Separations facility separates at the *start* of step `t` what it bought at
`t-1`: its first output trades are at `t = 1`, and every feed trade happens
at `t >= 0`.

Expected agreement: **bit-identical** quantities and mass fractions on every
row, because every number is produced by the same sequence of IEEE operations
(`Normalize`, `SepMaterial`'s `qty * eff`, `ExtractComp`'s subtract and
1e-6 threshold, `ResBuf`'s running total) and the port translates that
sequence. The two places where I expect a risk of last-bit differences are
named so a miss can be traced:

- **R1, composition identity.** Upstream's `Material::Absorb` and
  `ExtractComp` compare `Composition::Ptr` by *pointer*; the kernel's
  `Material` compares compositions by *value*. When two materials with
  value-equal but distinct compositions are squashed (common: steady
  throughput makes every step's separated composition value-equal), upstream
  does the add-and-renormalise arithmetic and a value comparison skips it.
  The port therefore carries its own composition-identity tag in its buffers.
  If a case misses at the ulp level in composition only, R1 is the first
  suspect.
- **R2, solver order.** With several bids on one request (a stream holding
  several materials) or several requests on one stream, the split of a step's
  quantity into rows depends on the greedy solver's arc order, which upstream
  takes from pointer-ordered sets. The FIFO pop makes the *materials* sent
  independent of that order but not the per-row split.

| Case | What it exercises | Prediction |
|---|---|---|
| s01 | element efficiencies (Pu 0.99, U 0.95), default `leftover_commod`, throughput 50 < feedbuf 200, Source 100/step | Feed rows every step t=0..9 (100, 100, 100, then 50/step once the 200 kg buffer is full: request = `feed.space()`); from t=1 one row each to KPu, KU, KW per step. ~37 rows. Bit-identical. |
| s02 | nuclide efficiencies, and a nuclide key overriding its element key in the same stream (U 0.3 + U235 0.6) | `fis` carries U235 at 0.6 and U238 at 0.3 of feed, Pu239 0.9, Pu241 0.8, **no Pu240** (no element key Pu); `am` Am241 0.5; leftover everything else. Bit-identical. |
| s03 | efficiencies summing to exactly 1 for every nuclide present | The leftover material is a rounding residue (0 or ~1e-15 kg) that is pushed but never bid (`quantity < eps_rsrc`); **no KW rows**. Bit-identical. |
| s04 | default (unlimited) throughput; `feedbuf_size` 30 limits intake | Feed 30/step, all of it separated the next step; pu and waste rows each step from t=1. Bit-identical. |
| s05 | two feed commodities with prefs [1,2], one mutual request set, two Sources with distinct recipes | Requests are mutual (`AddMutualReqs`), so both arcs share one demand of `feed.space()`. Higher-pref `b` (SB, 25/step) fills first, `a` (SA) tops up. Feed mixes two recipes, so the feed squash (Absorb with distinct compositions) is exercised. Bit-identical unless R1. |
| s06 | `feed_recipe` set; recipe-less Source supplies the requested composition | Source rows carry `spent2` composition, not `spent`. Bit-identical. |
| s07 | stream buffer 2.5 kg with no buyer: buffer fills and separation halts | t=1: `maxfrac = 2.5 / pu_qty < 1`, so only a fraction of feed is separated, the rest goes back to feed; from then pu buffer full (`space 0`, frac 0) and nothing more is separated: no u or waste rows after the first partial step, feed requests stop once feed is full. Bit-identical. |
| s08 | stream buffer 1.2 kg drained 0.7 kg/step by KPu; waste sink capacity 7.5/step | Repeated partial separations (`maxfrac` < 1 each step); pushed-back feed pieces squashed with fresh feed; the waste buffer accumulates and is drained 7.5/step in FIFO pieces. Highest R1/R2 exposure. Bit-identical expected. |
| s09 | custom `leftover_commod` "raff", `leftoverbuf_size` 500 (never reached), KR capacity 15/step | raff rows of 15 kg/step from t=1, leftover buffer grows. Bit-identical. |
| s10 | `leftoverbuf_size` 50 reached | **Upstream throws** (`ResBuf::Push` "breaks capacity limit") at the Tick in which leftover would exceed 50 kg, not a halt as the archetype's doc says: the leftover stream is not part of the `maxfrac` computation. Predicted at t=2 (≈38 kg of leftover per step). The port must return an error at the same step. |
| s11 | chain Source → X1 → X2 → Sinks; X2 buys X1's `tru` stream with throughput 0.3 and feedbuf 5 | X1 buys and sells, X2 buys from a Separations; X2's feed holds several X1 materials at once, so a feed squash of distinct compositions. Bit-identical unless R1. |
| s12 | two Separations competing for one Source (70/step); Y prefers its feed at 3 | Both request; Y's arc has the higher preference and fills first (up to 50 space), X gets the rest. Bit-identical. |
| s13 | three sinks (prefs 1, 2, 0.5; caps 30, 45, 200) on one stream; waste sink 1/step | Several trades per stream per step, filled in solver order (B, A, C); materials come out FIFO. R2 exposure. Bit-identical expected. |
| s14 | throughput 0 | **Upstream throws**: `feed.Pop(0, eps)` → `PopVector(0)` returns nothing → `Squash` of an empty vector throws "cannot squash zero resources". At t=1, the first Tick with feed. Port must error at t=1. |
| s15 | U 0.7 in stream a and U235 0.5 in stream b | Passes the EnterNotify `> 1` check (keys are summed per key, element and nuclide separately) yet asks for 1.2 of U235. **Upstream throws** at t=1 when stream b's `ExtractComp` leaves a negative U235 mass (`CreateFromMass` rejects negative quantities). Port must error at t=1. |
| s16 | Pu 0.7 + Pu 0.4 across streams | **Upstream throws** in EnterNotify (cumulative efficiency > 1), before any trade. Port must error before any trade. |
| s17 | `leftover_commod` equal to a stream commodity ("pu") | Both the pu buffer and the leftover buffer bid on "pu"; `GetMatlTrades` checks `leftover_commod` first, so **every pu trade is answered from the leftover buffer**, whichever bid won; the pu stream buffer is never drawn down. Preserved quirk. Bit-identical. |
| s18 | a stream with `buf_size` 0 | `frac = 0`, so `maxfrac = 0`: nothing ever separates; all feed is pushed back; feed fills to 25 and requests stop. Rows: feed trades only (10, 10, 5), no stream or waste rows. |
| s19 | duplicated stream commodity in the deck | `std::map` assignment: the **second** item (Pu 0.95, Am 0.5) wins. Bit-identical. |

## Deck amendment after the first run (2026-12-01)

The first run of the committed decks failed in **every** case whose
Separations kept the default `leftover_commod`, `default-waste-stream`:
CYCLUS's SQLite backend builds the table name `TimeSeriessupplydefault-waste-
stream` (and, for a Sink on it, `TimeSeriesdemand...`) and the `-` is an SQL
syntax error. That is an upstream output-layer defect, not archetype
behaviour, and nothing here can compare against a run that wrote no tables.
So every deck now sets `leftover_commod` to `waste` (the case parameters are
otherwise unchanged), and a new **s20** keeps the default to record the
failure. The predictions above are left as written; for s01 "default
`leftover_commod`" now reads `waste`.

## Results (2026-12-01; CYCLUS d4faab7 + CYCAMORE fee8c80, port at this commit)

Reference tables: `cyclus_output/separations/<case>.csv` (`run_cyclus.sh`),
`<case>.events.csv` and `<case>.failed` (`run_separations_events.sh`).

| Case | Rows (port / CYCLUS) | Qty bit-identical | Comp bit-identical | Events bit-identical | Prediction held? |
|---|---|---|---|---|---|
| s01 | 37 / 37 | 37 | 37 | 27/27 | yes (37 rows) |
| s02 | 37 / 37 | 37 | 37 | 27/27 | yes |
| s03 | 28 / 28 | 28 | 28 | 27/27 | yes: no waste rows (residue never bid) |
| s04 | 28 / 28 | 28 | 28 | 18/18 | yes |
| s05 | 38 / 38 | 38 | 38 | 18/18 | yes |
| s06 | 28 / 28 | 28 | 28 | 18/18 | yes |
| s07 | 20 / 20 | 20 | 20 | 21/21 | yes |
| s08 | 45 / 45 | 45 | 45 | 33/33 | yes |
| s09 | 31 / 30 | 29 of 29 outside the split group | 29 | 18/18 | no: R2 at t=8 (below) |
| s10 | upstream throws t=2 | port throws t=2, same error | | | yes |
| s11 | 75 / 75 | 75 | 75 | 63/63 | yes, after R1 fix (below) |
| s12 | 56 / 56 | 56 | 56 | 36/36 | yes |
| s13 | 37 / 36 | 35 of 35 outside the split group | 35 | 14/14 | no: R2 at t=7 (below) |
| s14 | upstream throws t=1 | port throws t=1, same error | | | yes |
| s15 | upstream throws t=1 | port throws t=1 ("negative quantity") | | | yes |
| s16 | upstream throws t=0 | port throws t=0 | | | yes |
| s17 | upstream throws t=1 | port runs | | | partly: R2 (below) |
| s18 | 3 / 3 | 3 | 3 | 15/15 | yes |
| s19 | 13 / 13 | 13 | 13 | 8/8 | yes |
| s20 | upstream SQLite failure | port runs | | | (deck amendment) |

**Totals:** 472 of 472 comparable rows bit-identical in quantity and every
mass fraction; 343 of 343 `SeparationEvents` values bit-identical; no
tolerance anywhere except the two R2 groups, whose totals agree to 3.7e-16
(s09) and 0 (s13) relative.

### What the misses were, in the order found

1. **Harness: SQLite `printf('%.17g')` is not round-trip.** It stops at 16
   significant digits (`printf('%.17g', 0.1/95.6)` gives
   `0.001046025104602511`; `%!.17g` gives `0.0010460251046025106`). Every
   case showed 1-ulp "differences" in recipe compositions that were the
   dump's, not CYCLUS's. Fixed in `run_cyclus.sh` and the events script
   (`%!.17g`); the source_sink tables were regenerated and still pass.
2. **CYCLUS runs on recipes re-read from its own database.** After the fix,
   every separated quantity was still 1 ulp off. Reading upstream:
   `XMLFileLoader::LoadRecipes` records each recipe (normalised, 
   `Composition::Record`) and `SimInit::LoadRecipes` -> `LoadComposition`
   rebuilds it from those fractions, so agents see `v / sum(v)`, not the deck
   values. The test now builds recipes that way (`recipe()` in the test);
   all quantities became identical. Also from `LoadComposition`: the reloaded
   recipe is marked `recorded_` under its old `QualId`, so recipe-composition
   rows carry the stored fractions un-renormalised; the test reports a
   recipe-composition row the same way.
3. **R1 (composition identity) on the Separations-to-Separations chain,
   s11:** 8 rows off by 1 ulp with the first version, which treated any
   received value-equal composition as one object. Upstream shares a pointer
   only for `Context::GetRecipe` compositions; X1's squashed outputs are new
   objects each step. Fixed in the port (`TagSource::received`): only a
   recipe-equal composition shares a tag. s11 then 75/75.
4. **R2 (solver arc order), s09 t=8 and s13 t=7:** a buffer holding two
   materials bids both on one request; CYCLUS matched the whole sale on the
   second bid's arc (1 row), the port on both (2 rows). Upstream orders a
   portfolio's bids in `std::set<Bid<T>*>` by heap address, so the split is
   whatever the allocator did that run (at s09 t=3 and t=6 CYCLUS split the
   same way the port does). The material sold is the same either way, as
   `GetMatlTrades` pops FIFO from the buffer; the test asserts the group
   totals and every other row bit for bit.
5. **R2, s17:** with `leftover_commod` equal to the stream commodity both
   buffers bid and every trade is answered from the leftover buffer. In
   CYCLUS the leftover-sized trade was answered first, emptying the buffer,
   and the stream-sized trade's 0 kg pop threw on the empty squash. The
   port answers in the other order and runs. A unit test
   (`leftover_shared_with_stream_throws_in_upstream_order`) feeds upstream's
   order and gets upstream's error.

### Upstream quirks reproduced deliberately

- A full **leftover** buffer throws rather than halting (s10), despite the
  archetype's documentation; it is not part of the `maxfrac` computation.
- **Zero throughput** throws (s14): `Pop(0)` squashes an empty vector.
- **Element and nuclide keys are summed separately** in the `> 1` check, so
  `U` 0.7 + `U235` 0.5 passes it and fails at the first Tick (s15).
- **A shared `leftover_commod`** draws every trade from the leftover buffer
  (s17); the stream buffer is never sold.
- **Duplicate stream commodities**: the last one wins (s19), as does a
  duplicate component inside one stream.
- `ExtractComp` drops remainder nuclides at **1e-6 kg** (`eps_rsrc`), not
  the material default threshold.
