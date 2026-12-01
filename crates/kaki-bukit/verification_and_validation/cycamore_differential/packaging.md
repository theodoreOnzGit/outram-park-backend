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

## Results

(Filled in after the run.)
