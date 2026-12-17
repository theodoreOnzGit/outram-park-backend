<!-- SPDX-License-Identifier: AGPL-3.0-only -->
# Exchange-kernel differential against libcyclus d4faab7

Research, education and V&V only; not for operational, licensing or
safety decisions (`RESPONSIBLE_USE.md`). AI-assisted, not human-reviewed.

Extends `../cyclus_differential_gh1431/` (enrichment, Kahan, `comp_math`,
decay) to the **dynamic resource exchange**: `cyc_limits`, the exchange graph,
the greedy solver and preconditioner, and the translation layer.

## Files

| File | What |
|---|---|
| `PREDICTIONS.md` | written and committed before the first comparison |
| `harness.cc` | calls libcyclus's own routines, unmodified; generates its inputs (fixed-seed `std::mt19937_64`, seed `6379636c75735845`) and prints inputs and outputs as 64-bit patterns |
| `build_and_run.sh` | builds the harness against the pinned install and writes `out.txt` (`P=<pin prefix> B=<conda env> bash build_and_run.sh`) |
| `out.txt` | the committed reference output (≈6 MB; two runs of the same binary are `cmp`-identical) |
| `../../tests/cyclus_exchange_differential.rs` | replays every input through the port and compares bit for bit |

Reference: CYCLUS d4faab7 built from source (prefix `pin/`), Boost 1.85
(`BOOST_VERSION 108500`), conda-forge toolchain `x86_64-conda-linux-gnu-c++
-O2`, glibc malloc.

## Methodology

1. **`cyc_limits`.** `eps()`, `eps_rsrc()`; `AlmostEq(a,b)`, `IsNegative(a)`,
   `boost::math::float_distance(a,b)` on a 51-value boundary grid crossed with
   itself (±0, ±denorm_min, ±DBL_MIN, ±DBL_MAX, ±inf, NaN, `eps()`,
   `-eps()`, `1+eps()` each ±3 ULP, …) plus 2000 random near-equal pairs
   (−5…+5 ULP at 1e−12…1e12), 2000 random finite bit patterns and 2000 pairs
   at `eps` scale.
2. **Graph + greedy solver.** 28 hand-picked graphs and 1500 random ones,
   each solved in 8 configurations (`exclusive_orders` on/off × no
   conditioner / default / weights `END` / weights `REVERSE`). Hand-picked:
   empty graph; request without arcs; zero target; total preference ties with
   equal agent ids; the `DBL_MAX` unlimited sentinel; NaN capacity
   (`0/0`) first, second, reached dynamically, and on a request node; exclusive
   quantities at −3…+3 ULP (both / request-only / bid-only exclusive);
   capacity-limited exclusive matches 0…3 ULP short; equal average preference
   broken by agent id. Random: 0–4 request groups (quantity, 0–2
   capacities), 0–4 supply groups (0–3 capacities, with `DBL_MAX` and exact 0
   drawn on purpose), 0–4 nodes each (exclusive with probability 0.3,
   exclusive bids often near-ULP copies of a request quantity, agent ids in
   {−1…3}, commodities {a,b,c}), arcs with probability 0.2–0.9, dyadic or
   continuous preferences, full-length unit-capacity vectors (0 drawn on
   purpose), commodity weights over {a,b,c,d} with some missing. Compared:
   error vs success, objective, ordered match list `(unode, vnode, qty)`,
   final request-group order, final node order in each request group.
3. **Translation.** 2 hand-picked + 1000 random `ExchangeContext<Product>`s:
   1–3 request portfolios (1–4 requests, exclusive p=0.25, mutual subsets
   p=0.35, 0–2 constraints) and 1–3 bid portfolios (1–5 bids, offers equal to,
   ±3 ULP of, or unrelated to the request quantity, exclusive p=0.3, explicit
   preference or the request's, 0–2 constraints). Converters: `Quantity`
   (upstream `TrivialConverter`), `Scaled(c)`, `Constant(c)` (harness functors
   `c * qty` and `c`, the same operations as the port's enum), and the
   request side's automatic `QtyCoeffConverter` (port `RequestMassCoeff`).
   Through `ExchangeTranslator::Translate`, the default `GreedySolver`, and
   `BackTranslateSolution`. Compared: portfolio quantities, group capacities,
   nodes, arcs (preference, exclusivity, `excl_val`, node preference, both
   unit-capacity vectors), trades, objective.

Pass criterion: bit-identical, every value. No tolerance.

## Results (2026-12-01)

| Routine | n | bit-identical | worst diff | note |
|---|---|---|---|---|
| `eps()`, `eps_rsrc()` | 2 | 2 | 0 | `1e-6` both |
| `AlmostEq` | 8601 | 8601 | 0 | NaN included |
| `IsNegative` | 8601 | 8601 | 0 | |
| `float_distance`, finite | 8304 | 8304 | 0 | after fix 1 |
| `float_distance`, non-finite | 297 | — | — | Boost throws `domain_error`; port returns a value by design |
| greedy solve, configurations | 12224 | 12224 | 0 | after fixes 2, 3 |
| … both sides error | 292 | 292 | — | 254 over-match `ValueError`, 38 `domain_error` |
| … matches | 17206 | 17206 | 0 | |
| translation cases | 1002 | 1002 | 0 | port fed in upstream's `std::set` order |
| … translated-graph lines | 21053 | 21053 | 0 | |
| … trades | 2577 | 2577 | 0 | |

### Port defects found and fixed

| # | Where | Defect | Cause | Fix |
|---|---|---|---|---|
| 1 | `limits::float_distance` | panicked on `i64` overflow for opposite signs at magnitude ≳ 1 — e.g. `(-1.0, 4.0)` — and was reached from the greedy solver; otherwise last-bit differences from Boost above 2^53 | bit-pattern subtraction in `i64`, one rounding; Boost splits at 0 and at binades and rounds per partial sum | step-for-step translation of Boost 1.85 `float_distance_imp` for finite arguments; `i128` key distance only for infinities |
| 2 | `GreedySolver::capacity_node` | differed when a node's first per-constraint cap is NaN (`0/0`) | upstream `std::min_element`/`max_element` return a first-position NaN; `std::min(NaN, q)` keeps it; `std::min(remain, NaN)` yields `remain` — the node's constraints are ignored and upstream then throws its over-match `ValueError` | start from the first cap, replace on strict `<`/`>` |
| 3 | greedy exclusivity adjustment, `ExchangeGraph::add_arc` | port continued where upstream throws | `tomatch = -inf` (negative-rounded group capacity over a unit capacity of 0) reaches `float_distance`, which throws `domain_error` | `limits::float_distance_checked` returns `CyclusError::Value` |

Differing configurations: 362 of 12224 in the first complete run (after
fix 1), 24 after fix 2, 0 after fix 3. The `float_distance` doc's claim that
"Boost documents the same construction" and that a NaN would "surface as a
rejected match" were false and are struck through in place.

### Upstream quirks (heap-address dependence)

- **`AvgPref`** sums `std::map<Arc,double>`, ordered by `Arc::operator<` on
  node *pointers*. In 4988 of 12224 configurations a request node's map
  iterated in non-insertion order (printed as `prefo` lines), and in 1307 the
  address-order sum differed in the last bits from the insertion-order sum
  the port uses. It changed a solution in **0** configurations: no two
  request nodes had averages close enough for the reordering to matter. A
  near-exact tie of averages *can* make upstream's node order depend on the
  allocator; the port is deterministic (`ArcId` order).
- **`BidPortfolio::bids()`** is `std::set<Bid<T>*>`, ordered by address. It
  iterated in non-creation order in 821 of 1002 cases (including case 0 with
  no deliberate scrambling; case 1, which frees same-size blocks first,
  happened to come out in creation order). Arc creation order follows it, and
  `ReqPrefComp` ties (equal preference, same requester and bidder agent)
  are broken by that order under `std::stable_sort`. Entering the port's
  bids in creation order instead changes the trades in **125** cases — e.g.
  case 0: three equal bids of 6 for a request of 10, and which bid receives
  6 vs 4 follows the allocator. The port's creation order is the sensible
  semantics; the comparison feeds it upstream's order to test the rest.
- `excl_bid_grps` is keyed by offer pointer (order of supply exclusion
  groups); the greedy solver never reads exclusion groups, so not compared.

### Not tested, and why

- Negative preferences: upstream drops such an arc in `AddArc`; the port's
  `Request::new`/`Bid::with_preference` reject non-positive preferences, so
  the port's `pref < 0.0` branch in `translate` is unreachable. A
  divergence of expressiveness (agents adjusting preferences below zero to
  veto a trade), not exercised here.
- cycamore's converters (`SWUConverter`, `NatUConverter`, `FissConverter`,
  `FillConverter`, `TopupConverter`) have no `Converter` variant; they belong
  to the archetype ports.
- `Material` offers (only `Product` here): the translation layer reads only
  `quantity()` through the port's converters, so a `Material` adds no path.
- `ProgSolver` (Coin-OR/Cbc) is not ported.
- Non-finite node quantities in `add_arc`: unit-tested only.
