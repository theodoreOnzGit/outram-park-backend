<!-- SPDX-License-Identifier: AGPL-3.0-only -->
# Predictions: exchange-kernel differential against libcyclus d4faab7

Written 2026-12-01 from reading upstream (`exchange_graph.{h,cc}`,
`greedy_solver.{h,cc}`, `greedy_preconditioner.{h,cc}`,
`exchange_solver.cc`, `exchange_translator.h`, `request_portfolio.h`,
`bid_portfolio.h`, `capacity_constraint.h`, `exchange_context.h`,
`cyc_limits.h`) side by side with `src/exchange/*` and `src/limits.rs`,
**before** the first comparison run. Committed separately so the order is
visible in history.

## P1. `cyc_limits`

| Routine | Prediction | Why |
|---|---|---|
| `eps()`, `eps_rsrc()` | bit-identical (`1e-6` both) | `context.cc` initialises `cy_eps = 1e-6`; nothing in the harness changes it |
| `AlmostEq`, `IsNegative` | identical on every input, NaN included | same expression; `std::fabs` vs a sign flip agree on every non-NaN, and NaN compares false either way |
| `float_distance`, finite, same sign | bit-identical | exact integer count, below 2^53 the count is representable |
| `float_distance`, opposite signs with large magnitude | **port panics** (integer overflow, release overflow checks are on) where `key(b) - key(a)` exceeds `i64` — e.g. `(-1.0, 4.0)` already does. Predicted defect, to be fixed (wider integer). After the fix, counts above 2^53 may still differ from Boost in the last bit, because Boost sums two partial distances as doubles while the port rounds once | read of `limits.rs` |
| `float_distance`, ±0 and subnormals | identical | Boost treats −0 = +0 and steps through subnormals; the port's monotone key does the same |
| `float_distance`, inf or NaN | **divergent by design**: Boost throws `std::domain_error`, the port returns a number (0 for NaN). Not reachable from the solver with finite node quantities | documented in `float_distance`'s doc |

## P2. Exchange graph + greedy solver (hand-built graphs)

Match list `(arc, qty)`, objective, final request-group order and final
node order per group:

- **Bit-identical on every case whose capacities contain no NaN**, for all
  eight configurations (`exclusive_orders` on/off × no conditioner / default
  conditioner / commodity weights `END` / `REVERSE`). The arithmetic is the
  same sequence of `min`, `/`, `-`, `+=` in the same order; sorts are stable
  on both sides with the same comparators.
- `exclusive_orders` changes only the pseudo-cost (hence the objective), not
  the matches: the greedy walk enforces exclusivity regardless.
- **Address-order dependence (upstream).** `AvgPref` accumulates over
  `std::map<Arc,double>`, and `Arc::operator<` compares node **pointers**, so
  for a request node with three or more preferences the summation order is
  heap-address order, not insertion order. Prediction: where the harness
  reports a map order different from insertion order, the average may differ
  in the last bit; it can change the solution only on an exact or near-exact
  tie of average preferences. Preferences drawn from a dyadic set (exact sums)
  cannot show it; continuous random ones may.
- **NaN capacity (predicted port defect).** `grp_cap / u_cap` is `0/0 = NaN`
  when a group capacity has been consumed to exactly 0 and a unit capacity is
  0 (a converter returning 0, as cycamore's `FillConverter` can). Upstream
  takes `std::min_element`/`std::max_element` of the per-constraint caps,
  which return the **first** element when it is NaN; `std::min(NaN, x)` is then
  NaN, and `std::min(remain, NaN)` is `remain` — upstream ignores every
  constraint on that node. The port folds from `±INFINITY` with `min2/max2`,
  which skips a NaN anywhere. Predicted: differs when NaN is the first
  capacity of a node with more than one capacity, or the only one; identical
  when NaN is not first. Fix: reproduce `min_element`/`max_element` exactly.
- Throwing cases (`UpdateCapacity` over-match ValueError): same cases error on
  both sides.

## P3. Translation layer (portfolios → graph → trades)

- Graph produced by `ExchangeTranslator::Translate` versus
  `ExchangeContext::translate`: group capacities, node quantities,
  exclusivity, agent ids, arc preferences, `excl_val`, and every unit capacity
  — **bit-identical**, when the port's bids are entered in the order
  upstream's `std::set<Bid<T>*>` iterated them.
- `AddMutualReqs` mass coefficients and portfolio quantity: bit-identical
  (same accumulate-then-divide order).
- Trades after the default `GreedySolver`: bit-identical under the same
  condition.
- **Address-order dependence (upstream).** `BidPortfolio::bids()` is a
  `std::set<Bid<T>*>` ordered by heap address, so arc creation order — and
  therefore the stable-sort tie-break among arcs of equal preference from the
  same bidder to the same requester — follows the allocator. Prediction: with
  fresh sequential allocations the set order equals creation order; a case
  that frees same-sized blocks first (glibc tcache, LIFO) reverses it, and
  then a tie between two bids of one bidder on one request is resolved
  differently from the port's creation order. The meaningful comparison is
  against the port fed in upstream's iteration order.
- Not expressible in the port: negative preferences (upstream drops the arc),
  cycamore's `SWUConverter`/`NatUConverter`/`FissConverter`/
  `FillConverter`/`TopupConverter` (the port's `Converter` enum has
  `Quantity`, `Scaled`, `Constant`, `RequestMassCoeff` only). Not tested here.
