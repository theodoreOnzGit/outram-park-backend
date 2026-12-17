# Conversion against CYCLUS/CYCAMORE at the pins

Issue #2011 (CYCAMORE `Conversion`). Decks: `inputs/conversion/*.xml`; recipes
as in `storage.md`. Facilities enter at t = 0 in the order listed.

## Predictions (written 2026-12-01, BEFORE any of these decks was run)

Conversion's two buffers are **bulk** `ResBuf`s: every push into a non-empty
buffer is absorbed into the one object it holds, so compositions blend
continuously. `Tick` moves `min(input, throughput)` from input to output; the
request is `input_capacity − input` with a capacity constraint of the same
size; the bid offers `min(output, request)` per request with a constraint of
the output quantity. The composition is passed through unchanged (no recipe).

| Case | What it exercises | Predicted outcome |
|---|---|---|
| c01_basic | throughput 4, input capacity default | S→C 10 ×12; C→K 4 ×11 (t 1–11); input grows 6 kg/step; comp A |
| c02_input_capacity | input capacity 15 | S→C 10, 9, then 4 per step; C→K 4 per step from t 1 |
| c03_two_incommods | two commodities (A 3, B 2), throughput 4 | input blends A and B continuously; C→K 4/step with compositions that drift towards the 3:2 blend; tests absorb bit for bit |
| c04_competing_sinks | sinks with prefs 1 (cap 3) and 2 (cap 5), throughput 7 | K2 takes 5, K1 takes 2, every step from t 1 |
| c05_defaults | throughput default (1e299) | everything converts each Tick; K (6/step) is the limit, output accumulates 4/step |
| c06_chain | Source → Conversion (thr 6, cap 8) → Conversion (thr 5) → Sink | 5/step reaches K from t 2; comp B |
| c07_zero_throughput | throughput 0 | upstream `Convert` calls `input.Pop(0)`, whose `Squash` of an empty vector throws "cannot squash zero resources together": CYCLUS is predicted to abort at t 1, and the port must fail the same way rather than run on |
| c08_full_chain | Source → Mixer → Conversion → Storage → Sink | 4 kg/step reaches the sink; composition 0.8 A + 0.2 C blended through the bulk buffers |
| c09_competing_sources | two sources on one commodity (A 3, C 3), input capacity 9, sink 2 | input fills to 9 then buys back what converts; supply split by source order |

## Results (2026-12-01; tables written with `%!.17g`)

Test: `tests/cycamore_differential_conversion.rs`, criterion
`assert_identical(case, &o, 0.0)`.

| Case | Rows | Qty bit-identical | Comp bit-identical | Prediction |
|---|---|---|---|---|
| c01_basic | 23 | 23 | 23 | held |
| c02_input_capacity | 23 | 23 | 23 | held (10, 9, then 4) |
| c03_two_incommods | 35 | 35 | 35 | held; blend order is CYCLUS's supplier address order (S2 first in the recorded run), read back from the table as in `storage.md` finding 3 |
| c04_competing_sinks | 34 | 34 | 34 | held (K2 5, K1 2) |
| c05_defaults | 23 | 23 | 23 | held (K 6/step) |
| c06_chain | 42 | 42 | 42 | held (5/step from t 2) |
| c07_zero_throughput | — | — | — | held: CYCLUS aborts at t 1 ("cannot squash zero resources together", no table); the port returns the same error (`CyclusError::Generic`) — an upstream quirk reproduced |
| c08_full_chain | 68 | 68 | 68 | held (4 kg/step reaches K) |
| c09_competing_sources | 44 | 44 | 44 | held |
| **total** | **292** | **292** | **292** | worst difference 0 |

Port additions: `ResBuf::push_bulk` (upstream bulk `Push`: the front object
absorbs every push). No Conversion-specific defect was found.
