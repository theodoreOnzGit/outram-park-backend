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
