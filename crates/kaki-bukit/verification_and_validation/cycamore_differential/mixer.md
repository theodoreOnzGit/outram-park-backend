# Mixer against CYCLUS/CYCAMORE at the pins

Issue #2010 (CYCAMORE `Mixer`). Decks: `inputs/mixer/*.xml`; recipes as in
`storage.md` (A, B, C, all mass basis). Facilities enter at t = 0 in the order
listed.

## Predictions (written 2026-12-01, BEFORE any of these decks was run)

Mixer order of events: `Tick` mixes what the stream buffers hold (target =
min(output space, buffer_i / ratio_i, throughput), each stream popped with
`Pop(ratio_i * target, eps_rsrc)` and absorbed into stream 0's material);
then the exchange (requests = each stream's buffer space, one portfolio per
stream, mutual requests over that stream's commodities; the output is sold by
a default `MatlSellPolicy`). Material received at t is therefore mixed at
t + 1 and sold at t + 1.

| Case | What it exercises | Predicted outcome |
|---|---|---|
| m01_two_streams | ratios 0.3/0.7, buffers 6/14, unlimited sources | S1→M 6 ×12, S2→M 14 ×12; M→K 20 ×11 (t 1–11), comp U235 0.012, U238 0.288, Pu239 0.49, Pu240 0.21 (to the last bit as CYCLUS's absorb produces it) |
| m02_renormalise | ratios 1 and 3 (sum ≠ 1, renormalised to 0.25/0.75), buffers 10/10 | t 0 buys 10 + 10; mixing is limited by stream 1 (10 / 0.75 = 13.33…): 13.33 kg mixed, the rest of stream 0 stays; refills by what was used |
| m03_three_streams_prefs | three streams, stream 0 has two commodities (prefs 2, 1), source-limited stream 2 (1 kg/step) | stream 0 fills from a1 (pref 2, 2 kg/step) then a2; mixing is limited by stream 2: 1 / 0.2 = 5 kg per step once the buffers fill |
| m04_throughput | `throughput` 5 | M→K 5 per step; streams refill only what was popped (1.25, 3.75) |
| m05_out_buf | `out_buf_size` 12, sink 1.5 | output fills to 12 then mixing is limited by output space, i.e. 1.5 per step after the sink drains it |
| m06_source_limited | stream 0 fed at 1.3/step, ratio 0.1, buffer 2 | stream 0 is the bottleneck: buffer content / 0.1 kg mixed per step, so 13 kg/step at steady state |
| m07_zero_ratios | ratios 0 and 0 | sum 0 → each ratio becomes 1/2; buffers 4/6, so 8 kg mixed per step after t 0 |
| m08_shared_commodity | the same commodity `a` on two streams | requests are told apart by request, not commodity: S1's 3 kg/step lands in whichever stream's request won it; this is the case that checks the port's request→stream bookkeeping |
| m09_competing_sinks | two sinks (prefs 1 and 2), throughput 9 | K2 (pref 2) takes 4 first, K1 4; 1 kg per step accumulates in the output |
| m10_chain_storage | Mixer → Storage (rt 2, throughput 3) → Sink | sources 4/step each, mixing 8/step until storage backs up; storage passes 3/step |
