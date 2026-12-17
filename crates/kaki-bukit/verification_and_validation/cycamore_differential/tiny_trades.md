# tiny_trades: the exchange's minimum recorded trade

> Research, education and V&V only. Not for nuclear facility operation,
> reactor control, licensing or safety-critical decisions (`RESPONSIBLE_USE.md`).
> AI-assisted draft: unreviewed by a human.

## Predictions (written 2026-12-01, before any case was run)

Upstream (cyclus `d4faab7`) has two thresholds in the exchange:

1. `GreedySolver::Condition` matches an arc only if `tomatch > eps()`
   (`greedy_solver.cc`; `eps()` = `cy_eps`, `<tolerance_generic>`, default 1e-6);
2. `TradeExecutor::RecordTrades` writes a `Transactions` row only if the sent
   resource's `quantity() > eps_rsrc()` (`trade_executor.h`;
   `<tolerance_resource>`, default 1e-6). **The trade is still executed**:
   `SendTradeResources` runs for every trade.

So with default tolerances no trade at or below 1e-6 kg exists at all, and a
1e-7 kg trade needs `<tolerance_generic>` below 1e-7. Such a trade then moves
material without leaving a row. Its effect is observable only indirectly:
the sink's space shrinks, so later recorded trades are smaller.

Before this change the port (a) used the constant `limits::EPS` in the
solver, Source and Sink, ignoring `SimInfo::eps`, and (b) recorded every
trade. Predicted results against CYCLUS (A is the tiny source, B a
1 kg/step source, K a sink of capacity 1 kg/step and maximum inventory
3.5 kg, 6 steps):

| case | deck | prediction before the port change | after |
|---|---|---|---|
| t1 | `tolerance_generic` 1e-9, A 1e-7 kg/step | **differs**: port's A never bids (1e-7 < 1e-6), so B's rows are 1.0 not 0.9999999 | identical: A's trades executed, not recorded |
| t2 | same, default tolerances | identical (A's bid is below `eps()` on both sides) | identical |
| t3 | default `tolerance_generic`, `tolerance_resource` 1e-3, A 5e-4 kg/step | **differs**: port records A's 5e-4 rows | identical |
| t4 | `tolerance_generic` 1e-9, A exactly 1e-6 kg/step | **differs** (port: no bid) | identical: 1e-6 is not `> eps_rsrc`, executed, not recorded |
| t5 | `tolerance_generic` 1e-9, A 2e-6 kg/step | identical (2e-6 is above both constants) | identical, A's rows recorded |

## Deck revisions after the predictions (before any port comparison)

1. The first decks put A and B on one commodity. CYCLUS then filled the
   whole request from B (its arc came first) and A was never matched in any
   case, so nothing about the thresholds was observable. A was moved to its
   own commodity `a`, preferred 2 to `b`'s 1, so A is matched first and its
   trades show up as a shortfall in B's rows. (The "t1: B's rows are
   0.9999999" prediction assumed that; with the first decks it was a miss.)
2. t3 first used A = 5e-4 kg. CYCLUS's last row then read
   `0.49949999999999956`, the port's `0.4995`: the sink accumulated
   `0.9995 + 0.0005` per step in **B-then-A** order in CYCLUS and A-then-B in
   the port. Upstream's order comes from `std::set<Trader*>` in
   `trade_executor.h` (`GetTradeResponses` iterates suppliers by heap
   address), so it is not a meaningful reference. A was changed to
   `2^-11` = 0.00048828125 kg, for which every sum is exact in either order.

## Results (2026-12-01)

| case | rows | quantity bit-identical | composition | before the port change |
|---|---|---|---|---|
| t1 | 4 | 4 | 4 | **differed** (A never bid; B 1.0) |
| t2 | 4 | 4 | 4 | identical |
| t3 | 4 | 4 | 4 | **differed** (A's rows recorded against the constant 1e-6) |
| t4 | 4 | 4 | 4 | **differed** (A never bid) |
| t5 | 8 | 8 | 8 | identical |

"Before" was measured by running the test against the port with the change
reverted, not inferred.

**Upstream behaviour confirmed:** a trade at or below `eps_rsrc()` is
**executed** (the sink's space shrinks by it: t1 B rows `0.9999999`, t3
`0.99951171875`, t4 `0.999999`, and the last row of each is short by A's
cumulative quantity) but **not recorded**. A trade at or below `eps()` is
never made at all (t2).

**Port change.** The recording rule (`quantity() > eps_rsrc`) was already in
`Simulation::do_exchange` from gh:#2017, but against the constant
`limits::EPS_RSRC`. It now reads `SimInfo::eps_rsrc`; the greedy solver
takes `SimInfo::eps` (`GreedySolver::with_eps`, used for `tomatch > eps()`
and its `IsNegative` over-match check); Source (`max_qty < eps()`, the
unpackaged-remainder test) and Sink (`amt < eps()`) read `SimInfo::eps`.
**Not done:** other `cyclus::eps()` / `eps_rsrc()` readers in the port
(`comp_math`, `ResBuf`, `Material`, other archetypes) still use the
constants, so a deck that sets a non-default tolerance is faithful only for
Source, Sink and the exchange.
