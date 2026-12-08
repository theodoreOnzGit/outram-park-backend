# Packaging and transport units: differential against CYCLUS/CYCAMORE at the pins (gh:#2017)

<!-- SPDX-License-Identifier: AGPL-3.0-only -->

Port of `cyclus/src/package.{h,cc}` (`Package`, `TransportUnit`), the
`Context` package registries, `Material`/`Product` package names
(`PackageExtract`, `ChangePackage`, `Resource::Package`), the `ResBuf`
`keep_packaging` path, `res_manip::Squash`'s package strip, the packaged
bids and trades of `toolkit/matl_sell_policy.cc` and CYCAMORE `source.cc`,
and `keep_packaging` on CYCAMORE `Sink` and `Reactor`. Reference: CYCLUS
`d4faab7`, CYCAMORE `fee8c80`, built from source (`run_cyclus.sh`).

## Predictions (written 2026-12-01, before any case below was run)

Each prediction is worked from the upstream source, not from a run.
"Package name" is the `Resources.PackageName` of a transacted resource,
dumped by `run_packaging_extra.sh` into `<case>.pkg.csv`.

| Case | Configuration | Predicted outcome | Why (upstream) |
|---|---|---|---|
| p01_source_first | Source thr 33.3, package `crate` [1, 7.7] `first`; Sink cap 100 | per step 4 trades of 7.7 and one of ≈2.5 (33.3 − 4·7.7 in binary64), all named `crate` | `GetFillMass`: fill = min(qty, 7.7), n = floor(33.3/7.7) = 4, remainder ≥ fill_min becomes a 5th partial package |
| p02_source_equal | package [20, 30] `equal`, thr 100, Sink cap 100 | 4 trades of 25 per step | floor(100/20)=5 ≥ ceil(100/30)=4, so fill = 100/4 |
| p03_equal_no_solution | package [3, 4] `equal`, thr 5, Sink cap 5 | 1 trade of 4 per step; the 1 kg left is not offered | floor(5/3)=1 < ceil(5/4)=2: fill to the max; 1 < fill_min |
| p04_fill_min_refuses | package [50, 60], Sink cap 40 | no transactions | qty 40 < fill_min 50 − eps_rsrc: `GetFillMass` is empty, no bid |
| p05_partial_refused | package [8, 10] `first`, thr 25, inventory 1000.3; Sinks A, B cap 30 | per step 2 trades of 10 to the first-matched sink; the 5 kg partial match to the other sink is refused (a zero material, not recorded); the source's last step offers nothing once 0.3 kg is left | per request bids [10, 10] (5 < 8 dropped); the capacity 25 leaves a 5 kg partial trade, `Package` of 5 kg is empty, 5 kg pushed back to the inventory; `Transactions` records only `quantity > eps_rsrc` |
| p06_tu_first | package [1, 10] `first`, TU [2, 3] `first`, thr 100, Sink cap 100 | 9 trades of 10 per step | 10 packages; TU fill 3, (10/3)·3 = 9 |
| p07_tu_equal | as p06, TU [2, 4] `equal`, thr 70 | 6 trades of 10 per step | 7 packages; 7/2=3 ≥ ceil(7/4)=2, TU fill floor(7/2)=3, (7/3)·3 = 6 |
| p08_tu_hybrid | as p06, TU [3, 4] `hybrid`, thr 50 | 4 trades of 10 per step | 5 packages: 5/3=1 < ceil(5/4)=2 → fill 4; 1 left < fill_min 3 |
| p09_tu_trade_cut | package [1, 10], TU [1, 3] `first`, thr 50; Sinks A, B cap 40 | 3 trades of 10 per step, all to the sink matched first; the other sink gets nothing | each request bids (4/3)·3 = 3 packages; capacity 50 matches 5; `GetMatlTrades` ships `MaxShippablePackages(5)` = 3 and drops the rest unanswered |
| p10_storage_pkg | Source thr 10 → Storage package [2, 7] `first` → Sink cap 20 | Storage→Sink: 7 and 3 per step, named `crate` | sell policy `GetFillMass(10)` = [7, 3] |
| p11_storage_pkg_tu | as p10, package [1, 3] `first`, TU [1, 3] `first` | Storage→Sink 3 trades of 3 per step while stocks < 18 (1 kg more stays behind each step), then 6 trades of 3 once the offer reaches 18–20 kg | offer min(20, stocks) packaged as 3s plus a remainder; `MaxShippablePackages(n)` = (n/3)·3 |
| p12_storage_quantize_pkg | Storage sell_quantity 5, package [1, 5]; Source thr 12; Sink cap 20 | exclusive bids of 5; Storage→Sink trades of 5, named `crate` | `set_package` accepts: `GetFillMass(5)` = [5], fmod(5, 5) = 0 |
| p13_storage_quantize_bad | sell_quantity 10, package [1, 5] | CYCLUS fails at entry; the port refuses at entry | `GetFillMass(10)` = [5, 5], size > 1 → `ValueError` |
| p14_reactor_keep | Source package `assembly` [100, 100] → Reactor (r01 parameters, keep_packaging default true) → Sink | fuel trades of 100 named `assembly`; spent discharges keep `assembly` | Reactor buffers keep packaging; `Transmute` and `Pop` do not touch the name |
| p15_reactor_strip | as p14, keep_packaging false | same quantities as p14; spent discharges named `unpackaged` | `ResBuf::Push` calls `ChangePackage()` |
| p16_sink_keep_false | as p01, Sink keep_packaging false | rows identical to p01 | a sink never sells, and stripping a name records nothing |
| p17_tu_unpackaged | unpackaged Source, TU [1, 2] `first` | no transactions | one package per request; `MaxShippablePackages(1)` = (1/2)·2 = 0 |
| p18_storage_strips_incoming | Source package [1, 7] → Storage (unpackaged) → Sink | Source→Storage named `crate`; Storage→Sink `unpackaged` | Storage's buffers do not keep packaging; `Pop` squashes |
| p19_uniform_refused | package `uniform` | CYCLUS runs (random fills); the port refuses with an error naming gh:#2016 | the RNG is not ported yet |

Expected comparison: every case bit-identical in quantity, composition and
package name, since the port translates the same arithmetic in the same
order; p13 and p19 are compared as "both refuse" / "port refuses".

### Predictions for the random strategies (gh:#2016, written before running them)

The RNG is now ported (`src/random/`, bit-identical to libcyclus,
`../cyclus_random_differential/`). Upstream `Package::SetDistribution`
builds `UniformDoubleDist(fill_min, fill_max)` for `uniform` and
`NormalDoubleDist((min+max)/2, (max−min)/6, min, max)` for `normal`;
`GetFillMass` draws one fill per full `fill_max` still available, then
packages the remainder (≥ `fill_min`) without drawing. Every `GetFillMass`
call draws: the Source's per-request bid and again its `Package()` of each
popped trade; a sell policy's bids and its trades' `Package()`. Each deck
has one random-drawing agent only, because upstream orders bids and trade
responses across suppliers by heap address.

| Case | Configuration | Predicted outcome |
|---|---|---|
| p19_uniform_refused (name kept, the port no longer refuses) | Source thr 10, package `crate` [1, 3] `uniform`, Sink cap 100, default seed | all 16 rows bit-identical, named `crate` |
| p20_source_normal | as p19 with `normal`, seed 17, 4 steps | bit-identical |
| p21_storage_normal | Source thr 10 unpackaged → Storage sell package [0.5, 2.5] `normal` → Sink cap 100, seed 23, 5 steps | bit-identical |

## Method

Decks `inputs/packaging/p*.xml` (generated by hand-written parameters; the
`<package>` and `<transportunit>` elements sit in the `<simulation>` block,
which the pinned schema interleaves freely). Reference tables:
`run_cyclus.sh <prefix> packaging` (transactions, compositions) and
`run_packaging_extra.sh <prefix>` (the same transactions with
`Resources.PackageName`, `<case>.pkg.csv`; a failing run leaves
`<case>.failed`). Rust side: `tests/cycamore_differential_packaging.rs` builds
each deck through the API (`Context::add_package`,
`Context::add_transport_unit`, `Source::with_packaging`,
`Storage::with_packaging`, `Sink::with_keep_packaging`,
`Reactor::with_keep_packaging`) and compares both tables with zero
tolerance. Mass-basis recipes, so `AtomicMasses::MassNumber` is exact.
Source throughput and inventory omitted in a deck are `CY_LARGE_DOUBLE`, as
the schema default.

## Results (2026-12-01, CYCLUS `d4faab7` + CYCAMORE `fee8c80`)

| Case | Rows | Quantity + composition | Package name | Prediction |
|---|---|---|---|---|
| p01_source_first | 20 | bit-identical | identical | held (5th package 2.4999999999999965 kg) |
| p02_source_equal | 16 | bit-identical | identical | held |
| p03_equal_no_solution | 4 | bit-identical | identical | held |
| p04_fill_min_refuses | 0 | identical (none) | — | held |
| p05_partial_refused | 100 | bit-identical | identical | held (2 × 10 kg/step to A, B's 5 kg refused, last trade step 49) |
| p06_tu_first | 36 | bit-identical | identical | held (9/step) |
| p07_tu_equal | 24 | bit-identical | identical | held (6/step) |
| p08_tu_hybrid | 16 | bit-identical | identical | held (4/step) |
| p09_tu_trade_cut | 12 | bit-identical | identical | held (3/step, all to A) |
| p10_storage_pkg | 22 | bit-identical | identical | held |
| p11_storage_pkg_tu | 67 | bit-identical | identical | **missed** (see below) |
| p12_storage_quantize_pkg | 24 | bit-identical | identical | held |
| p13_storage_quantize_bad | — | both refuse at entry ("not fully packagable") | — | held |
| p14_reactor_keep | 11 | bit-identical | identical (spent `assembly`) | held |
| p15_reactor_strip | 11 | bit-identical | identical (spent `unpackaged`) | held |
| p16_sink_keep_false | 20 | bit-identical, equal to p01 | identical | held |
| p17_tu_unpackaged | 0 | identical (none) | — | held |
| p18_storage_strips_incoming | 17 | bit-identical | identical | held |
| p19_uniform_refused | ~~CYCLUS 16 random rows~~ | ~~port refuses, naming gh:#2016~~ | — | held (superseded below) |

### Random strategies (gh:#2016, 2026-12-01, after the RNG was ported)

| Case | Rows | Quantity | Composition + package name | Prediction |
|---|---|---|---|---|
| p19_uniform_refused | 16 | **16 bit-identical** | identical | held |
| p20_source_normal | 20 | 17 bit-identical; 3 differ, worst **6.1e-16** relative | identical | **missed** |
| p21_storage_normal | 30 | 28 bit-identical; 2 differ, worst **9.0e-16** relative | identical | **missed** |

Every drawn fill is bit-identical (the RNG stream is in step). The rows
that differ are capacity remainders: the greedy solver's last match on a
supplier is `cap - m1 - m2 - ...`, subtracted in arc order, and upstream
builds a supplier's arcs by iterating `BidPortfolio::bids_`, a
`std::set<Bid*>` — **heap-address order** — while the port uses insertion
order (the draw order). With equal fills (`first`, `equal`, and p19's
uniform draws happened to agree) the order cannot show; with distinct random
fills it moves the remainder by a few ulp. Checked for p20, not assumed: in
each of the 4 steps CYCLUS's remainder equals `10 - m1 - m2 - m3 - m4` in
the order CYCLUS recorded the trades (12 of the 24 orders give that value),
and the port's equals the same subtraction in its draw order, a different
order (4 of 24 give the port's value). CYCLUS's four p20 steps each sum to
exactly 10.0 kg, as the port's do. ~~p21 is attributed to the same cause
by analogy, not dissected row by row.~~

**CORRECTED 2026-12-01: the p21 attribution above was wrong as stated**
(coordinator review). At step 2 no subtraction order of the other five rows
from 10 gives CYCLUS's 1.9729869879911175 (all 120 orders give ...157, the
port's value, or ...153/...148/...144), and CYCLUS ships 10.000000000000002
kg that step, more than one step's receipt. Investigated, with the same arc
order as the root cause but a different mechanism:

- Step 1: CYCLUS matches and pops the six bids in heap-address order; the
  last pop takes the remainder bid, computed in draw order, and leaves
  **1.55e-15 kg** in the Storage's stocks (the port's draw-order pops empty
  the stocks exactly; it ships the same six quantities).
- Step 2: CYCLUS's stock is 10 + 1.55e-15 = 10.000000000000002, so
  `GetFillMass` gives the remainder **1.9729869879911175**; the port's,
  from exactly 10, is ...157. Same five draws.
- Step 3 leaves 6.7e-16 kg in CYCLUS's stocks; at step 4 it is popped
  together with the next drawn fill, and the squash is
  **1.7389931501199492** where the draw (and the port's row) is ...498.

Proven, not inferred: `p21_storage_normal` replays the sales with the port's
own RNG, `Package::get_fill_mass`, `ResBuf::pop_qty_eps`, `squash_all` and
`Resource::package`, matching `min(bid, capacity left)` in a given order.
In the order CYCLUS recorded the trades it reproduces **all 25**
Storage→Sink rows of CYCLUS bit for bit; in draw order it reproduces the
port's 25 rows bit for bit. So the only difference is the arc order, which
follows heap addresses upstream.

These are accepted as round-off from operation order, below the 1e-9
code-to-code allowance (root `CLAUDE.md`), ~~and **flagged for the
maintainer**~~ and accepted by the maintainer 2026-12-01 (gh:#1614: "1614 ok"). Bit-identity would need the port to reproduce CYCLUS's heap
layout, which no build fixes. The test (`case_remainder_order`) asserts the
compositions and package names exactly, bounds the number of differing rows
and their size, for p20 asserts the remainder identity above, and for p21
the two replays.

**400 of 400 compared rows bit-identical** in quantity, composition and
package name; worst difference 0. Every existing differential in the crate
(Source/Sink, Storage, Reactor, Mixer, Conversion, Enrichment, Separations,
FuelFab, institutions) still passes unchanged after the kernel changes.

**The p11 prediction was wrong, and the port and CYCLUS agree on the
correct answer.** I predicted the stocks would grow by 1 kg a step until the
20 kg offer cap. In fact the offer at step 7 is 16 kg = [3, 3, 3, 3, 3, 1]:
six packages, and `MaxShippablePackages(6)` for a `first` unit of 3 is 6, so
the remainder package ships too (16 kg) and the stocks return to 10 kg. The
pattern is 9 kg/step with 16 kg every seventh step (steps 7 and 14). My
error was forgetting that the partial package counts toward a full transport
unit.

## Kernel changes this needed (all minimal, all gh:#2017)

- `src/package.rs` (new): `Package`, `TransportUnit`, `exceeds_split_limits`,
  `cvt_i32` (x86-64 `double`→`int`, which decides when upstream throws).
- `Context`: package and transport-unit registries.
- `Material`/`Product`/`Resource`: `package_name`, `package_extract`,
  `change_package`, `unpackage`, `Resource::package`. `Material::extract_qty`
  and `extract_comp` now give an unpackaged piece (upstream `ExtractComp`);
  `Product::extract_qty` keeps the package (upstream `Extract`).
- `ResBuf`: `keep_packaging` (default false); pushes strip the package
  otherwise; `squash_all` strips (upstream `Squash`).
- `MatlSellPolicy`: `init_in_context`, `set_package`, `set_transport_unit`;
  packaged bids and trades.
- `Simulation` trade execution: a supplier may answer a **prefix** of its
  orders, and a response of `quantity <= eps_rsrc` is delivered but not
  recorded (upstream `RecordTrades`).
- `Source` now holds upstream's inventory buffer (remainders pushed back,
  quantity arithmetic in upstream's order) and drops its old `qty < EPS`
  skip, which upstream does not have.

## Upstream quirks reproduced (not fixed)

- `Material::ChangePackage` checks the **current** package's fill limits,
  `Product::ChangePackage` the new one's.
- `MatlSellPolicy::GetMatlTrades` and `Source::GetMatlTrades` ship only the
  first package of a trade and drop the rest.
- `GetFillMass(0)` with `fill_min` 0 throws (`floor(0/0)` → `INT_MIN`).
- A `first` transport unit ships nothing below one full unit (p17: one
  unpackaged lot and a unit of 2 → zero trades).
- An XML `<transportunit>` without `fill_max` fails to load (DBL_MAX → int →
  `INT_MIN` → "must be non-negative").

## Not ported

`uniform` and `normal` package strategies: they need the RNG (gh:#2016).
`Package::get_fill_mass` refuses them; `set_package` with a quantize refuses
them exactly as upstream does.
