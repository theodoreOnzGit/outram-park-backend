# FuelFab differential (gh:#2008)

CYCAMORE `FuelFab` (`cycamore/src/fuel_fab.{h,cc}` at `fee8c80`) against
this crate's port, `src/agents/fuel_fab.rs`, through the shared comparator
(`tests/common/cycamore_diff.rs`). Decks: `inputs/fuelfab/*.xml`. Tables:
`cyclus_output/fuelfab/`. Test: `tests/cycamore_differential_fuelfab.rs`.

## Predictions (written 2026-12-01, BEFORE any deck was run)

Recipes are mass basis unless stated. `natu` = U235 0.007 / U238 0.993,
`uox` = U235 0.04 / U238 0.96, `depu` = U235 0.002 / U238 0.998,
`pustream` = Pu239 100 / Pu240 10 / Pu241 1 / Pu242 1, `pustreamlow` = Pu239
80 / Pu240 10 / Pu241 1 / Pu242 1, `pustreambad` = Pu239 1 / Pu240 10 /
Pu241 1 / Pu242 1, `mox` = U235 0.7 / U238 100 / Pu239 3.3.

Weights by hand from the PyNE `simple_xs` values (thermal): U238 0, Pu239 1,
U235 ~0.663, Pu240 ~-0.257, Pu241 ~+1.357, Pu242 ~-0.014. So natu ~0.0047,
uox ~0.027, pustream ~0.9, pustreambad ~-0.02 (BELOW natu: neutronically
useless as fissile, which is what forces the top-up branch).

Common timing argument, which every prediction below uses. At t=0 every
buffer is empty, so each bid-side stream constraint is
`max(0, CY_NEAR_ZERO) = 1e-8 kg` divided by a converter value of order 1,
which is below the greedy solver's `eps = 1e-6`: **no fuel moves at t=0**,
only feed. A buffer filled to its size at step t posts no request at t+1
(space 0), so a buffer drained at t+1 is refilled at t+2: a step that sells
fuel from a full buffer is followed by a refill one step later.

| Case | Configuration | Predicted outcome | Why |
|---|---|---|---|
| c01_thermal | fill natu 1000, fiss pustream 1000, thermal; sink 10 kg/step `uox` | t0: 1000 natu + 1000 pu in. t1: 10 kg sold, no refill. t2-t4: 10 kg sold and both buffers topped up by what t1..t3 used. 12 rows. Fuel ~2.7 % Pu by mass. | Fill/fiss branch; equal-weight blend. |
| c02_fast | as c01 with `fission_spectrum_ave` | Same row structure as c01; Pu fraction differs from c01 (fast weights: U235 ~0.54, not 0.66). | Fast branch of `CosiWeight`, fast nu values. |
| c03_fill_limited | as c01, fill_size 5 | Fuel sold only when fill is full: ~5.1 kg at t1, t3 (fill drained to 0 exactly by the eps snap), fill refills t2, t4. | `FillConverter` binds; the `abs(qty - inv) < eps` snap empties the buffer. |
| c04_fiss_limited | as c01, fiss_size 0.1 | ~4 kg sold every other step (t1, t3); fiss refills 0.1 kg at t2, t4. | `FissConverter` binds. |
| c05_throughput | as c01, throughput 15, two sinks 10 each | 15 kg per step t1-t4: one sink 10, the other 5. | Throughput constraint (trivial converter). |
| c06_fiss_prefs | fiss_commods [puA, puB], prefs [1, 2]; puA supplies pustream, puB pustreamlow | All fissile bought on puB; fuel blended from pustreamlow (higher Pu fraction than c01). | Mutual requests; higher preference wins. |
| c07_fill_mutual | fill_commods [natu, depu], default prefs; both sources | Fill bought from ONE source only per step (mutual requests); expect the first-listed natu on a preference tie. | `AddMutualReqs` + default prefs. |
| c08_topup_swap | fill natu, fiss pustreambad, topup pustream, all 10000, throughput 10000, sink 10 uox | t0: three feeds in. Fuel each step t1+ made of fiss + topup only: natu never re-bought after t0. pustream re-bought from t2. | Fiss weight below fill: topup branch. |
| c09_topup_idle | fill natu, fiss pustream, topup uox (size 100) | Topup bought once (t0) and never used or re-bought; fuel as c01. | `TopupConverter` returns 0 on the fill/fiss branch. |
| c10_topup_limited | as c08, topup_size 0.1 | Fuel much less than 10 kg (topup binds), every other step. | `TopupConverter` binds. |
| c11_impossible | sinks request pure Pu239 (above fiss, no topup) and `depu` (below fill) | No fuel moves at all; only the two t0 feeds. | Neither weight span covers the target: no bid (warning only). |
| c12_straight_fill | upstream `ProvideStraightFill_ZeroFiss`: fiss commod has no supplier, sink requests natu 100 | 6 rows in 6 steps: 3 fill receipts (t0, t2, t4), 3 sales (t1, t3, t5) of pure natu. | `fiss.count() == 0` branch in GetMatlTrades. |
| c13_straight_fiss | upstream `ProvideStraightFiss_WithZeroFill` | 6 rows, as c12, of pure pustream. | `fill.count() == 0` branch. |
| c14_zero_throughput | upstream `ZeroThroughput`: sizes 3.9/3.5/3.3, sources 1 kg/step | Buffers fill 1 kg per step until full (last pieces 0.9, 0.5, 0.3 up to round-off); no fuel; nothing after t3. | `throughput == 0` returns no bids. |
| c15_mox_chain | Sources pu, natu, depu → FF1 (natu + pu → `moxhi`) → FF2 (depu + moxhi → fuel) → sink `mox` 10 kg/step | FF1 sells to FF2 from t1; FF2 sells to the sink from t2; the FuelFab both buys and sells. | Multi-step chain. |
| c16_no_fiss_recipe | as c01 with fiss_recipe empty | Fissile requested with a blank composition and still supplied as pustream; fuel identical to c01 from t1. | `NewBlankMaterial` request; recipe-less bid falls back to `c_fill`. |
| c17_competing | two FuelFabs (fill natu vs depu) each throughput 6, one sink 10 uox | Sink gets 6 from one fab and 4 from the other every step from t1. | Competing bidders, tie broken by bid order. |
| c18_homogenous | upstream `HomogenousBuffers` without lifetimes: fiss_size 4 fed by a 0.01 kg/step Zr90-bearing source and a natu source, two 4 kg uox sinks | Runs without the over-match error; fiss buffer squashed to one composition each step. | Buffers squashed after accept. |
| c19_pu244 | fiss recipe Pu239 90 / Pu244 10 (Pu244 absent from `simple_xs`) | Runs; Pu244 contributes p = 0 (weight +0.0024 per atom fraction, not an error). | `InvalidSimpleXS` caught as zero cross sections. |
| c20_blank_sink | fill pure U238, fiss pustream, sink with NO recipe | **CYCLUS throws** at t1 (`cannot squash zero resources together`): the blank target has weight 0 = fill weight, fiss fraction 0, and `fiss.Pop(0)` squashes an empty vector. The port must fail the same way. | Upstream quirk: zero-quantity pop. |
| c21_resonance | as c01 with spectrum `resonance_integral` | Runs (the third, uncached branch of `CosiWeight`, fast nu values); a different blend from c01/c02. | Non-default spectrum. |

## Results (2026-12-01)

Reference: CYCLUS `d4faab7` + CYCAMORE `fee8c80` built from source, run by
`run_cyclus.sh` (with the `%!.17g` dump, see finding 1). Port:
`tests/cycamore_differential_fuelfab.rs`, `cargo test --release`.
Nuclear data supplied to the port: PyNE `simple_xs` and `atomic_mass` from
the pinned install's `cyclus_nuc_data.h5` (provenance in the test's `//!`).

**230 of 230 transaction rows bit-identical in quantity and in every mass
fraction, across 20 cases; c20 aborts in both codes at t=1 with the same
cause.** Worst relative difference 0 everywhere. Re-run after merging develop `9ad86fb3` (Reactor, Separations,
Enrichment, the exchange-solver fixes, `mass_frac` as multiply-by-1/sum,
`DEFAULT_THRESHOLD` = 1e-6): unchanged, 230 of 230; the regenerated CYCLUS
tables differ from the committed ones only in the order of same-step rows
(heap-address order), which the comparator sorts away.

| Case | Rows | Qty bit-identical | Comp bit-identical | Prediction |
|---|---|---|---|---|
| c01_thermal | 12 | 12 | 12 | held (12 rows; fuel 2.26 % Pu-239 by mass) |
| c02_fast | 12 | 12 | 12 | held |
| c03_fill_limited | 8 | 8 | 8 | held (5.130 kg at t1, t3; refills t2, t4) |
| c04_fiss_limited | 8 | 8 | 8 | held (3.943 kg every other step) |
| c05_throughput | 16 | 16 | 16 | held (10 + 5 kg per step) |
| c06_fiss_prefs | 12 | 12 | 12 | held (all fissile from puB) |
| c07_fill_mutual | 12 | 12 | 12 | held (natu only) |
| c08_topup_swap | 10 | 10 | 10 | held (natu never re-bought) |
| c09_topup_idle | 13 | 13 | 13 | held (top-up bought once, unused) |
| c10_topup_limited | 9 | 9 | 9 | held (2.03 kg every other step) |
| c11_impossible | 2 | 2 | 2 | held (no fuel) |
| c12_straight_fill | 6 | 6 | 6 | held |
| c13_straight_fiss | 6 | 6 | 6 | held |
| c14_zero_throughput | 12 | 12 | 12 | held |
| c15_mox_chain | 20 | 20 | 20 | held (FF1 sells from t1, FF2 from t2) |
| c16_no_fiss_recipe | 12 | 12 | 12 | held |
| c17_competing | 18 | 18 | 18 | held; the tie went to FB (6 kg) over FA (4 kg), which the prediction left open |
| c18_homogenous | 18 | 18 | 18 | deck revised before comparison (below) |
| c19_pu244 | 12 | 12 | 12 | held |
| c20_blank_sink | — | — | — | held: both abort at t=1 (`cannot squash zero resources together`; port: `cannot squash an empty resource list`) |
| c21_resonance | 12 | 12 | 12 | deck revised before comparison (below) |

Two decks were changed after their first CYCLUS run and before any port
comparison, because as first written they exercised nothing: **c18** (fill
natu, sinks `uox`) sold no fuel at all, since the squashed Zr-bearing fissile
stream weighs less than `uox`; it now fills with pure U-238 and sinks request
`depu`, so the squashed composition reaches the output. **c21**
(`resonance_integral`, pustream) also sold nothing: Pu-240's resonance
absorption (8112 b) makes pustream weigh below the target; it now uses pure
Pu-239. Both originals are recorded here, not hidden; neither was a
comparison the port could pass or fail.

### Findings

1. **Harness defect: SQLite's `printf('%.17g')` is not 17 digits.** It
   produced at most 16 significant digits (measured: 116 663 of 200 000
   random doubles round-trip; `%!.17g`: 200 000 of 200 000). First runs here
   showed spurious 1-ulp "differences" in quantity and composition. Fixed on
   develop by the coordinator (3d85f962) with the same change.
2. **CYCLUS does not simulate a deck's recipe as written.** `cyclus` records
   each recipe to `Compositions` as `Normalize(mass, 1)`, then `SimInit`
   rebuilds the simulation's recipes from those rows. A pustream recipe
   written `100/10/1/1` is therefore simulated as its normalised mass
   fractions, and the blend fractions moved by 1 ulp, which moved the
   matched amount from 9.999999999999998 to exactly 10 kg. Found by building
   an instrumented `libcycamore` (prints in `GetMatlBids`/`GetMatlTrades`):
   the weights were identical and the atom maps were normalised. The test
   builds its recipes the same way (normalised, then `from_mass`). **This
   applies to every archetype differential whose recipes are not already
   normalised.**
3. **Recording rule for recipe compositions.** Because a reloaded recipe is
   marked `recorded_`, a material still carrying it reports the recipe's
   mass map as loaded, not normalised a second time. The shared
   `port_rows` always renormalises, which moved the last bit on Pu rows;
   the test uses a local `port_rows_recorded` (recipe compositions reported
   as stored). Worth moving into `tests/common/cycamore_diff.rs`.
4. **Kernel: per-offer converters.** Upstream's three fuel-fab converters
   evaluate the *offer's* weight, so a constraint-wide coefficient
   (`Converter::Scaled`) cannot represent them; the old doc saying so was
   wrong and is struck through. Added `Converter::BidSupplied(k)` and
   `Bid::with_converted`: the bidder evaluates its converter on its own
   offer at bid time (same inputs, same bits) and translation reads it back.
   Also note: with no top-up stream, the converters' `w_topup` is
   `CosiWeight(c_fill)`, not the bid loop's 0; the port keeps both.
5. **Ties are stable in the reference.** c05 (which sink gets 10 kg), c07
   (which filler wins a preference tie) and c17 (which fab supplies 6 kg)
   depend on upstream's heap-address bid order (`std::set<Bid*>`). Re-running
   CYCLUS 10 times (6 for c07) gave the same split every time, and the port
   matches it; a different allocator could flip these splits without either
   code being wrong, in which case compare per-step totals instead.
6. **Upstream quirk reproduced (c20):** a blank-composition fuel request
   (weight 0) against a pure-U-238 filler (weight 0) gives fissile fraction 0,
   and `fiss.Pop(0)` squashes an empty vector and aborts the simulation.

No defect was found in the FuelFab port itself once the comparison was
sound; every row matched bit for bit on the first sound run.
