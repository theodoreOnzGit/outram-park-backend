<!-- SPDX-License-Identifier: AGPL-3.0-only -->
# Storage with random buy-policy modes vs CYCLUS d4faab7 + CYCAMORE fee8c80 (gh:#2016)

Decks: `inputs/storage_random/*.xml`, written by
`make_storage_random_inputs.sh`. Each is Source `S` (commodity `u`, recipe
A, mass basis) → Storage `T` → Sink `K` (commodity `s`), except r17 (two
Storages `T1`, `T2` sharing one Source). Reference tables: `run_cyclus.sh
$PIN storage_random` (transactions) and `run_storage_random_extra.sh $PIN`
(upstream's `BuyPolActiveDormant` table and the recorded seed). Port test:
`tests/cycamore_differential_storage_random.rs`.

## Predictions (written and committed before any deck was run)

How the seed reaches the generator: `xml_file_loader.cc` reads
`<control><seed>` as an `int` (default 20160212; 0 means "seed from the
clock", not used here), stores it in the `uint64_t SimInfo::seed`
(sign-extended), and `RandomNumberGenerator::Initialize` passes it to
`mt19937::seed(const uint32_t&)`, so only the low 32 bits count: `-5` seeds
with `2^32 - 5`. The port's `Context::new` does the same from
`SimInfo::seed`.

Draw order in the buy policy (`matl_buy_policy.cc`): at `EnterNotify`,
`init_active_dormant` samples the active length, then samples the dormant
distribution once **only to test its sign** (the value is discarded), then,
if non-negative and no cumulative cap, samples the first dormant length;
every `GetMatlRequests` with `MakeReq() && !dormant(t)` samples the size
fraction; `CheckActiveDormantCumulativeTimes` re-samples active and dormant
at the end of each dormant period; the cumulative cap re-samples the dormant
length in `AcceptMatlTrades`. The port's Storage enters at its first Tick
rather than at build; with one random consumer per deck nothing else draws
in between, so the order is the same.

| case | mode | seed | prediction |
|---|---|---|---|
| r01 | size Uniform [0.2, 0.9), max_inv 30, sink 4/step | default | all rows bit-identical in quantity and composition; BuyPolActiveDormant rows identical (one `Active` 1, then one per step) |
| r02 | as r01 | 42 | identical; quantities differ from r01 (different stream) |
| r03 | size Normal(0.5, 0.2) on [0, 1] (defaults) | 7 | identical |
| r04 | size Normal(0.6, 0.3) on [0.3, 0.8] | -5 | identical; Info.Seed records -5 |
| r05 | active Uniform{1..4}, dormant Fixed 2 | 123 | identical, incl. active lengths |
| r06 | active Fixed 3, dormant Uniform{0..3} | 99 | identical; a dormant length 0 can occur and is handled as upstream |
| r07 | active Normal(3, 1) on [1, INT_MAX], dormant Fixed 1 | 2024 | identical (lrint ties-to-even) |
| r08 | active Fixed 2, dormant Normal(2, 1.5) | 31337 | identical |
| r09 | active Binomial end p 0.3 (negative binomial(1, 0.3): failures before a success, may be 0), dormant Fixed 2 | 5 | identical |
| r10 | active Fixed 2, dormant Binomial end p 0.5 | 6 | identical |
| r11 | active FixedWithDisruption (4, else 1 with p 0.4), dormant Fixed 2 | 8 | identical |
| r12 | active Fixed 3, dormant FixedWithDisruption (1, else 5 with p 0.3) | 9 | identical |
| r13 | active Uniform{1..5}, dormant Normal(2, 1), size Uniform [0.1, 1.0), max_inv 30 | 2147483647 | identical |
| r14 | cumulative cap 10, dormant Uniform{1..3} (active Uniform built but unused) | 11 | identical; only dormant lengths drawn |
| r15 | cumulative cap 10, dormant Binomial end p 0.4 | 12 | identical |
| r16 | active Binomial end p 1 (always 0 steps), dormant Fixed 2 | 13 | identical; Poisson with mean 0 returns 0 in the Release build (Boost's `mean > 0` assert is compiled out) |
| r17 | two Storages, both size Uniform, one Source 10/step | 77 | **may differ**: the two policies draw in the exchange's trader order, `std::set<Trader*>`, i.e. heap-address order; the port uses build order. Identical only if the addresses happened to ascend in build order |
| r18 | as r01, `<seed>20160212</seed>` explicit | 20160212 | table identical to r01's (the default seed) |

## Change after the predictions were committed

r04 was written as `r04_size_normal_bounds_negseed` with `<seed>-5</seed>`.
CYCLUS rejected the deck before running: the schema types `seed` as
`nonNegativeInteger` ("Extra element seed in interleave"). A seed above
`INT_MAX` (tried: 4294967291, not committed) passes the schema and then
aborts in `lexical_cast<int>` (`bad lexical cast`). So a deck can only seed
CYCLUS with 1..2147483647, and the 32-bit truncation in `Initialize` is
unreachable from a deck; it is still exercised through the API by the
kernel harness (`../cyclus_random_differential/`, seeds 2^32 - 1, 2^32 + 7
and 2^64 - 5). r04 was renamed `r04_size_normal_bounds` with seed 3; nothing
else changed.

## Results (2026-12-01)

All 18 cases are bit-identical, on the first run, in quantity and
composition (`assert_identical(.., 0.0)`), and every sampled active/dormant
length matches upstream's `BuyPolActiveDormant` table row for row; each
case's recorded `Info.Seed` equals the seed the port was given.

| case | transactions (all bit-identical) | active/dormant rows (all identical) |
|---|---|---|
| r01 size Uniform, default seed | 59 | 1 |
| r02 size Uniform, seed 42 | 59 | 1 |
| r03 size Normal, defaults | 59 | 1 |
| r04 size Normal, bounds [0.3, 0.8] | 59 | 1 |
| r05 active Uniform | 34 | 14 |
| r06 dormant Uniform | 37 | 14 |
| r07 active Normal | 46 | 14 |
| r08 dormant Normal | 28 | 14 |
| r09 active Binomial | 33 | 16 |
| r10 dormant Binomial | 41 | 22 |
| r11 active FixedWithDisruption | 35 | 14 |
| r12 dormant FixedWithDisruption | 45 | 16 |
| r13 all random | 63 | 16 |
| r14 cumulative cap, dormant Uniform | 39 | 7 |
| r15 cumulative cap, dormant Binomial | 42 | 8 |
| r16 active Binomial p = 1 | 17 | 20 |
| r17 two random Storages | 84 | 2 |
| r18 = r01 with the default seed written out | 59 | 1 |
| **total** | **839** | **182** |

Interpretation:

- The draw order described above (active, a discarded dormant sample, the
  first dormant length; a size per requesting step; resampling at the end of
  each dormant period and at the cumulative cap) is confirmed: a missing or
  extra draw anywhere would shift the stream and change every later length
  and quantity.
- r18's table equals r01's after sorting; CYCLUS listed the two runs' rows in
  a different order within a step (heap-address trader order, which the
  comparator already ignores).
- r17 matched, so in this run the two policies' traders ascended in build
  order. That is this run's heap layout, not a property of CYCLUS: with
  several random consumers, upstream's draw order (`std::set<Trader*>`) can
  differ between builds or runs, and the port's (build order) is one of the
  orders upstream can produce.
- No defect was found in the buy policy's sampling logic: the existing
  `init_active_dormant` / `SetNextDormantTime` translation already sampled in
  upstream's order.
