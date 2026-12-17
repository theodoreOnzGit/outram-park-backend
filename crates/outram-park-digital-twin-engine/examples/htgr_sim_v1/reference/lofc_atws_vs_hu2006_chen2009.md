# The pressurised LOFC without scram against the HTR-10 2003 test (gh:#1721, gh:#2039)

> Research, education and V&V only. Not for licensing, operation or
> safety decisions. AI draft, unreviewed. **`htgr_sim_v1` is not in
> validation** (engine `AGENTS.md`). This is an **uncalibrated
> comparison**, run because the maintainer asked for it (2026-12-03,
> "Compare can"), **not a validation gate**: nothing here is pinned by a
> test, and no input was moved toward the measurement. The measured curves
> are the check, never an input.

## 1. What is compared

**The test.** HTR-10, 15 October 2003: the helium circulator was switched
off at 3.3 MW with the rods left where they were (ATWS); the protection
system closed the blower baffle and isolated the secondary 12 s later; the
primary stayed **pressurised**; the reactor shut itself down on its
temperature feedback, then went critical again about an hour later and
settled at a low power set by the passive heat removal.

| Key | Source | File (`docs/reactor-scoping/htr10-th-data/`) | Content |
|---|---|---|---|
| [H06] | Hu, Wang & Gao (2006), *Nucl. Eng. Des.* 236, 677-680, Fig 3 | `lofc-power-short-h06-fig3.csv`, `lofc-blower-speed-h06-fig3.csv` | measured relative power and blower speed, 0-338 s |
| [C09] | Chen et al. (2009), *Nucl. Eng. Des.* 239, 1010-1018, Figs 4, 6 | `lofc-power-short-c09-fig4.csv`, `lofc-power-long-c09-fig6.csv`, `lofc-blower-speed-c09-fig4.csv` | measured relative fission power 0-500 s and 0-10800 s (re-criticality), blower speed |
| [J09] | Jun, Lim & Lee (2009), *Nucl. Eng. Technol.* 41(3), Tab 2 | (initial state only) | 3315 kW, 1.457 kg/s, 212 degC inlet, 2476 kPa |

Each file's header carries its digitisation method and read error. The
[J09] flow coastdown (`lofc-flow-coastdown-j09-fig6.csv`) is **not used**:
its header says it was tuned to the power curve, so it is not a measurement.
The thermocouples (`lofc-thermocouples-c09-figs8-11.csv`) are not compared
here (the plant trend log carries no reflector-position temperatures that
map onto them; `nee_soon`'s record compares them for the same R-Z core).

**The model.** `htgr_sim_v1` on its default tier (the R-Z porous core in the
plant loop, gh:#2033), with the primary helium pressure as a state
(gh:#1721, on by default), run headless:

```text
OUTRAM_TREND_LOG=<log> cargo run --release --example htgr_sim_v1 -- \
    --headless 114000 600 --lofc-at 600
```

`--lofc-at` (added for this record) starts `Scenario::Lofc` at 600 s of
plant time: the circulator trips (the loop flow drops to its 0.01 kg/s trip
floor, `TRIPPED_HELIUM_FLOW_KG_PER_S`), the primary is sealed, the
secondary isolates 12 s later, and the rods stay at the opening insertion
(the protection system is not armed). The run covers 10800 s after the trip,
the span of [C09] Fig 6. The one-node tier (`--tier one-node`) is run the
same way as the ablation. Relative power is the model's fission power over
its own value at the trip; the measurement is normalised to its own
pre-trip power by the authors.

**Why 600 s.** The plant opens with the delayed-neutron precursors empty
(engine `AGENTS.md`: accepted), so the power first falls and refills over
the first ~10 min. 600 s is where the earlier DLOFC records tripped
(`rz_tier_dlofc.md`, `helium_pressure_1721.md`), so the three are
comparable with each other.

## 2. Known mismatches, stated before the run

None of these is changed to close a gap. Each one's expected direction is
given so the result can be read against it.

| # | Mismatch | Model | Test | Expected effect on the comparison |
|---|---|---|---|---|
| M1 | Opening state ([J09] Tab 2) | 1.29 kg/s, 250 degC inlet, 3.0 MPa at opening; 3315 kW | 1.457 kg/s, 212 degC, 2476 kPa, 3315 kW | the power matches; the flow and inlet do not (the test's state is not what the plant opens at) |
| M2 | The plant is not steady before the trip (gh:#2040) | the steam generator over-cools the loop: core inlet 523 -> ~317 K and pressure 3.0 -> ~1.84 MPa by 600 s (`helium_pressure_1721.md` s.5.4); fission ~3.37 MW at 600 s, still moving | steady at 3.3 MW | a cold lower core at the trip (a heat sink after it, so the core cools faster: earlier re-criticality); the gas ~26 % less dense than the test's, so weaker in-vessel natural circulation (buoyant flow ~ density^2, ~0.55x; nee_soon's NC-OFF ablation returned **earlier**) |
| M3 | Xenon off (gh:#2039) | `HtgrKinetics::enable_xenon_at_equilibrium` is test-only; no Xe-135 | xenon builds after the shutdown | earlier re-criticality; nee_soon's XE-OFF moved its return ~1070 s earlier and raised its late power |
| M4 | No neutron source | `htgr_sim_v1`'s kinetics has none | Am-Be start-up source, presence Unknown | a deeper fall of the subcritical power, so a later climb back and a higher first peak (nee_soon SRC-OFF: +1110 s to 1 %, first peak 123 % against 20 %) |
| M5 | Flow stop | instant, to 0.01 kg/s at the trip (no coastdown, no baffle timing) | blower coasts (0.78 of speed at 12 s, [C09] Fig 4), baffle closed at 12 s | the model's power falls **earlier**: low at 10-30 s |
| M6 | Loop after the trip | the 0.01 kg/s floor still runs core outlet gas through adiabatic loop CVs (SG isolated, no wall heat) back to the core inlet | baffle closed; the real loop's metal is not adiabatic | a slow loop heat-up and a rising primary pressure (sealed inventory, `p ~ M / sum(V/T)`) |
| M7 | Measured quantity | kinetics fission power | ex-core neutron detectors, relative | taken as the same; not checked |

**Does any of them invalidate the comparison?** Not the short term (0-500 s):
the power fall is set by the stored heat and the temperature coefficients of
the core at about the test's power, and M1/M2/M5 change it in a stated
direction. **The long term (re-criticality) is a comparison of a different
plant state**: M2, M3 and M4 each move the return time by ~1000 s in
nee_soon's ablations, two of them earlier and one later. A hit or miss on the
re-criticality time is therefore weak evidence about the core model either
way; it is recorded, not explained away.

## 3. Prediction, written before any LOFC run (2026-12-03)

Basis: the pre-trip state at 600 s of the same opening (`helium_pressure_1721.md`
s.5.4 and `rz_tier_dlofc.md` stage 6): fission ~3.37 MW, decay ~0.22 MW,
hottest fuel zone ~1268 K, centre fuel ~1051 K, bed mean ~927 K, RCCS +
heads ~145 kW, core inlet ~317 K, ~1.84 MPa, 184.26 kg; and the ATWS DLOFC
of `rz_tier_dlofc.md` stage 6 B (pressure as a readout then): relative
fission 0.886 / 0.584 / 0.33 / 0.134 / 0.017 at +10 / 30 / 60 / 120 / 300 s,
re-criticality burst at +39 min, peak 14 % at +44.5 min.

### 3.1 The R-Z LOFC (`--lofc-at 600`)

| # | Quantity | Predicted (model) | Measured | Probability |
|---|---|---|---|---|
| L1 | relative power at +10 s | 0.85-0.92 (**low**, M5) | 0.99 [C09]/[H06] | 80 % |
| L2 | ... at +30 s | 0.55-0.65 | ~0.75 | 70 % |
| L3 | ... at +60 s | 0.30-0.38 | ~0.44 | 65 % |
| L4 | ... at +100 s | 0.16-0.24 | 0.204 | 60 % |
| L5 | ... at +200 s | 0.03-0.06 | 0.047 | 60 % |
| L6 | time to 1 % of the pre-trip power | 230-330 s | ~330 s | 65 % |
| L7 | minimum relative power | 1e-5 to 1e-3, at 15-40 min | not resolved (below the figure's axis) | 50 % |
| L8 | power back above 1 % (re-criticality) | **1500-4500 s** after the trip (central ~3000 s: earlier than measured, M2/M3 outweigh M4) | ~4210 s [C09] Fig 6 | 55 % |
| L9 | first re-criticality peak | 5-40 % of the pre-trip power, 100-400 s after the 1 % crossing | 24.7 % at 4400 s | 55 % |
| L10 | after the first peak | damped oscillation, a second peak 800-2500 s later, lower than the first | 9.7 % at ~5610 s | 50 % |
| L11 | long-term fission (mean of the last 30 min, 9000-10800 s) | 0.02-0.04 of pre-trip (70-135 kW: RCCS ~140 kW minus decay ~40 kW, minus the reflectors still heating) | ~0.054 (~180 kW) | 60 % |
| L12 | earlier than the ATWS DLOFC? | the LOFC returns **later** than the DLOFC (in-vessel natural circulation at ~1.8 MPa carries heat up into the top reflector, which nee_soon's NC-OFF says delays the return), by 300-3000 s | - | 55 % |
| L13 | hottest fuel zone | +5 to +25 K in the first 2 min, then falling; maximum over 3 h 1270-1300 K (997-1027 degC), far below 1600 degC | not measured | 75 % |
| L14 | centre fuel | heats over the first hour by +10 to +60 K from its minimum (less than the DLOFC's +52 K: the circulation lifts heat out of the centre) | - | 55 % |
| L15 | primary pressure | **rises** from ~1.84 MPa to 2.0-2.8 MPa by 3 h: sealed inventory, the 0.01 kg/s floor carries ~900 K core outlet gas round adiabatic CVs and warms the 171 kg of the RPV annuli (M6) | not digitised; 2.476 MPa at the start | 65 % |
| L16 | primary helium inventory | constant to round-off (184.26 kg) | - | 99 % |
| L17 | RCCS + heads | 130-160 kW throughout | - | 75 % |
| L18 | bed natural-circulation upflow after the trip | 0.01-0.1 kg/s (nee_soon at 2.48 MPa: 0.04-0.093 kg/s; x ~0.55 for the density) | not measured | 55 % |

### 3.2 The one-node ablation (`--tier one-node --lofc-at 600`)

The one-node tier opens at the GUI's rods (0.45) and settles near 6 MW, not
3.3 MW, with one lumped bed node and no natural circulation; its passive
path is the five-leg chain.

| # | Quantity | Predicted |
|---|---|---|
| O1 | short-term fall | slower than the R-Z tier at the same relative time (one lumped capacity, no hot spot), **does not reach 1 %** within 600 s (the earlier one-node LOFC ATWS records reached 1.7-3.6 % at minimum, `lofc_atws_reactor_shuts_itself_down`, from 16 MW) |
| O2 | long term | no distinct re-criticality peak: the power settles smoothly at the passive path's level, 0.15-0.30 MW (0.03-0.06 of pre-trip) |
| O3 | pressure | as L15, rising |

### 3.3 The ATWS DLOFC rerun, pressure state on (`--dlofc-at 600`)

Same run length (10800 s after the rupture), so the depressurised and the
pressurised cases sit side by side. What moved since `rz_tier_dlofc.md`
stage 6 B: the pressure is a state of the helium CVs (blowdown from
~1.84 MPa, to 0.2 MPa ~60 s after the break, `helium_pressure_1721.md`
s.5.4), not a readout from 3.0 MPa.

| # | Quantity | Predicted |
|---|---|---|
| D1 | relative power at +10 / 30 / 60 / 120 / 300 s | within +-0.03 of stage 6 B's 0.886 / 0.584 / 0.33 / 0.134 / 0.017 (the blowdown carries < 1 % of the core's heat) |
| D2 | time to 1 % | 250-330 s |
| D3 | re-criticality (back above 1 %) | 1800-3500 s after the rupture (stage 6 B: fission > 10 kW at +39 min) |
| D4 | first peak | 5-25 % |
| D5 | long term (last 30 min) | 0.015-0.035 of pre-trip: lower than the LOFC (no natural circulation, nee_soon NC-OFF's late power 70 against 109 kW) |
| D6 | pressure | ~0.1013 MPa after ~2 min, held |

### 3.4 Fishy: stop the run

- the inventory moving in the LOFC (no break);
- the pressure moving opposite to the loop's mean gas temperature;
- the bed mean rising while RCCS + heads exceeds fission + decay with no
  stored heat flowing in;
- a power excursion above the pre-trip power;
- the hottest zone rising by hundreds of K in minutes;
- the RPV-annuli (core inlet) gas hotter than the core outlet;
- a non-finite value, an R-Z solver refusal, or the ledger residual
  growing past 1e-9 of a step.

*(Sections 1-3 are committed before any LOFC run. Everything below is
written after the runs.)*

## 4. What the runs showed (2026-12-03)

Three runs, `--headless 114000 600`, the trip or rupture at 600 s and
10800 s after it, each watched live through its trend log
(`OUTRAM_TREND_LOG`, one row per plant second): the R-Z LOFC (`--lofc-at
600`, binary from `349f18ba8`), the one-node LOFC (`--tier one-node`, same
binary), and the R-Z ATWS DLOFC (`--dlofc-at 600`, binary from `23526283c`
after stop 1). Model traces, decimated to 10 s (1 s for the first 10 min
after the trip): `lofc_atws_vs_hu2006_chen2009/traces_*.csv`. Figures and
the script that draws them (`plot_lofc_overlay.py`, matplotlib) are in the
same folder.

**Whole-plant energy ledger over the 11400 s** (cumulative residual against
the fission + decay source): R-Z LOFC -6.7e-2 J of 3.41 GJ (-2.0e-11);
one-node LOFC +5.7e-2 J of 9.98 GJ (+5.7e-12); R-Z DLOFC +0.17 J of
3.43 GJ (+5.1e-11). The LOFC helium inventory held at 184.2649 kg (R-Z)
and 184.4013 kg (one-node) to the last printed digit.

### 4.1 Stop 1: the ATWS DLOFC, +2913 s after the rupture

The first DLOFC run stopped itself at t = 3512.6 s (+2913 s): the R-Z
core refused its helium properties, *"KTA helium fits (extended) cover 1-100
bar and 293-1773 K; got 0.99998 bar, 590.6 K"*. The rows before it:

| t after rupture, s | fission, MW | core inlet (RPV annuli), K | pressure, MPa | inventory, kg |
|---|---|---|---|---|
| +2408 | 0.0446 | 823.1 | 0.10118 | 4.074 |
| +2800 | 0.2575 | 816.1 | 0.10029 | 4.074 |
| +2905 | 0.1483 | 813.9 | 0.10002 | 4.074 |
| +2912 | 0.1431 | 813.7 | 0.10000 | 4.074 |

**Cause.** After the blowdown the 0.01 kg/s trip floor carried hot core
gas into the drained, adiabatic RPV annuli (122 K -> 824 K at +2257 s),
pushing a little more gas out; the break then closed (`p = p_cav`). From
+2257 s the
loop gas **cooled** with the core, and with the break one-way
(`primary_helium` module doc: "No backflow through the break") the sealed
4.074 kg fell below the cavity pressure and then below the 1 bar floor of
the R-Z helium. The module doc's claim that the pressure "cannot
undershoot" the cavity was therefore wrong for a long transient.

**Correction (`23526283c`, not a clamp):** the break is two-way. Below
the cavity pressure the same orifice admits cavity gas,
`A C_d G(p_cav -> p')`, implicit in the end pressure, at
`CAVITY_GAS_TEMPERATURE_K` (the RCCS 50 degC boundary, **ASSUMED**), booked
in the helium mass ledger and the energy ledger (net break enthalpy). The
gas that comes in is helium, not air (one species, stated in the module
doc): it sets the pressure, which settles on the cavity's within ~10 s of a
100 K step cooling
(`a_cooling_drained_primary_draws_cavity_gas_in_and_holds_the_cavity_pressure`:
within 1e-3 at 11.4 s, exact at 300 s; sealed, the same cooling gives
0.0728 MPa). The plant's cooling is ~1 K/min, so the offset in the run is
far below that. **What did not move:** the isolated DN65 blowdown (0.2 MPa
at 59.5 s, 163.21 kg by 300 s) and the plant DLOFC test (first break flow
7.052 kg/s, 0.2 MPa at 61.0 s, 0.10206 MPa and 171.06 kg out at 150 s,
worst step ledger 2.203e-10); its helium mass ledger moved -1.4e-13 ->
-2.75e-13 kg, round-off. Two test tolerances changed, both stated in the
tests: the blowdown test's mass check now counts the backflow, and its
energy-gap floor adds 1e-15 of the CVs' own energy (round-off on ~1e7 J;
it failed at 1.2e-9 J against the old 1 J floor once the tail settled
from both sides). The rerun matches stop 1's rows to the printed digits up
to +2400 s (re-criticality crossing 2390.8048 s then, 2390.8052 s now).

### 4.2 Run 2, the R-Z LOFC: no stop

Nothing crossed the s.3.4 list. One trend did run beyond its prediction
and was checked against the heat balance rather than stopped: the primary
pressure (L15). With the circulator tripped the loop still carries the
0.01 kg/s floor (`TRIPPED_HELIUM_FLOW_KG_PER_S`, documented as a numerical
floor, not a flow) from the core outlet (~880 -> 700 K) round adiabatic CVs
to the core inlet. That moves `0.01 c_p (T_out - T_in)` = 29 kW at +60 s,
17 kW at +1 h, 6 kW at +3 h (0.155 GJ over the 3 h, against 1.49 GJ to
the RCCS) out of the core and into the gas; the RPV annuli warm
317 -> 592 K, and a sealed inventory follows them: 1.84 -> 3.35 MPa
(`p ~ M / sum(V/T)`, 592/317 = 1.87 against 3.35/1.84 = 1.82). It is the
balance of the stated omission M6, so not a defect in the step; it is a
defect in what the loop carries after a trip (gh:#2053).

| t after trip | rel. power | decay, MW | RCCS + heads, MW | hottest zone, K | centre, K | bed mean, K | core inlet, K | pressure, MPa | bed upflow, kg/s |
|---|---|---|---|---|---|---|---|---|---|
| 0 | 1 (3.391 MW) | 0.222 | 0.1447 | 1267.6 | 1050.1 | 926.7 | 316.7 | 1.842 | 0 |
| +10 s | 0.887 | 0.218 | 0.1446 | 1271.2 | 1055.7 | 930.1 | 316.4 | 1.838 | 0.018 |
| +2 min | 0.134 | 0.126 | 0.1443 | 1281.8 | 1078.3 | 943.2 | 323.4 | 1.895 | 0.020 |
| +10 min | 9.7e-4 | 0.073 | 0.1435 | 1271.4 | 1093.5 | 940.8 | 344.0 | 2.026 | 0.034 |
| +1 h | 1.1e-9 | 0.044 | 0.1393 | 1207.5 | 1179.6 | 923.3 | 456.1 | 2.641 | 0.088 |
| +1.5 h | 0.038 | 0.042 | 0.1373 | 1171.8 | 1171.8 | 915.0 | 503.4 | 2.895 | 0.091 |
| +5543 s (first peak) | 0.184 | 0.059 | 0.1371 | 1178.7 | 1178.7 | 920.3 | 506.7 | 2.912 | 0.089 |
| +2 h | 0.064 | 0.043 | 0.1356 | 1166.5 | 1139.0 | 922.4 | 540.4 | 3.090 | 0.084 |
| +3 h | 0.0433 | 0.039 | 0.1333 | 1144.9 | 1048.9 | 927.5 | 591.5 | 3.354 | 0.070 |

The hottest fuel peaks at **1281.96 K (1008.8 degC) at +94 s**; from about
+1.35 h the hottest fuel zone is the centre one (the two columns meet).
Bed natural-circulation upflow 0.018 kg/s at +10 s, 0.092 kg/s at +1.35 h.

### 4.3 Run 3, the one-node ablation: no stop, the same pressure artefact larger

Pre-trip 5.768 MW (the GUI's rods on the one-node bed). The floor carries
~20-45 kW from a 1280 K core outlet, and the RPV annuli warm 411 -> 896 K:
**2.37 -> 5.14 MPa at +3 h**, far above the 3.0 MPa design pressure, with
no relief modelled in a LOFC. Same cause as above, larger because the
one-node outlet is ~500 K hotter. The power was not stopped for it: the
bed's own balance (fission + decay ~0.62 MW against a passive loss of
~0.57 MW into a reflector heating ~12 K/h, RCCS 0.16 MW) closes.

### 4.4 Run 4, the ATWS DLOFC after the correction: no stop

Blowdown unchanged from `helium_pressure_1721.md` s.5.4 (0.2016 MPa and
140.9 kg out at +60 s, 0.1018 MPa and 160.2 kg at +120 s, 180.19 kg by
+30 min); then 0.101325 MPa held, the backflow bringing 0.59 kg back in
from +40 min (4.08 -> 4.67 kg). Hottest zone peak 1282.4 K at +99 s;
centre fuel 1050.1 -> 1158.6 K at +3 h; RCCS + heads 144.7 -> 136.6 kW.

## 5. Prediction against result, and against the measurement

Measured values read from the digitised files (`t` after the trip): [C09]
Fig 4 and [H06] Fig 3 for the first 500 s (they agree to 0.01), [C09] Fig 6
for the long term. **One digitisation defect found and left out of the
plot, not edited:** [C09] Fig 4's columns at 220-256 s read 0.50 with a
half-width of 0.47 (a column spanning the curve and something near the
top of the frame) and one at 253.87 s reads 0.975; both are dropped by
`plot_lofc_overlay.py` (`MAX_HALFWIDTH`, `C09_FIG4_CONTAMINATED_S`). The
[H06] curve covers the same span cleanly.

### 5.1 The R-Z LOFC

| # | Quantity | Predicted | Model | Verdict | Measured | Model - measured |
|---|---|---|---|---|---|---|
| L1 | rel. power, +10 s | 0.85-0.92 | **0.887** | hit | 0.99 | **-0.10** (instant flow stop, M5) |
| L2 | +30 s | 0.55-0.65 | **0.585** | hit | 0.74 | **-0.15** |
| L3 | +60 s | 0.30-0.38 | **0.332** | hit | 0.41 | -0.08 |
| L4 | +100 s | 0.16-0.24 | **0.178** | hit | 0.20 | -0.02 |
| L5 | +200 s | 0.03-0.06 | **0.049** | hit | 0.047 | +0.002 |
| L6 | to 1 % | 230-330 s | **350 s** | miss (+20 s) | 335 s (Fig 4; 358 s from Fig 6) | **+15 s** |
| L7 | minimum | 1e-5 to 1e-3 at 15-40 min | **1.0e-9 at +3336 s** (56 min) | miss: 4-6 decades deeper, later | below the figure's axis | - |
| L8 | back above 1 % | 1500-4500 s (earlier than measured) | **5338 s** | **miss: late, the wrong side** | 4215 s | **+1123 s** |
| L9 | first peak | 5-40 %, 100-400 s after the 1 % crossing | **18.4 % at 5543 s** (+205 s) | hit | 24.6 % at 4395 s (+180 s) | -6.2 points, +1148 s |
| L10 | after it | damped, second peak 800-2500 s later, lower | **7.7 % at 7312 s (+1769 s)**, then 5.3 % (8732 s), 4.8 % (10061 s) | hit | 9.7 % at 5597 s (+1202 s), then a plateau | -2.0 points; period 1.5x |
| L11 | mean, 9000-10800 s | 0.02-0.04 | **0.0424 (144 kW)** | miss (just high) | 0.054 (180 kW) | **-21 %** (-36 kW) |
| L12 | LOFC later than the DLOFC | by 300-3000 s | **by 2947 s** (5338 against 2391 s) | hit (at the edge) | - | - |
| L13 | hottest zone | +5 to +25 K in 2 min; max 1270-1300 K | **+14.4 K at +94 s; max 1282.0 K** | hit | - | - |
| L14 | centre fuel, first hour | +10 to +60 K, less than the DLOFC | **+129 K** (1050 -> 1180 K); DLOFC +52 K | **miss, wrong sign of the difference** | - | - |
| L15 | pressure | rises to 2.0-2.8 MPa by 3 h | **3.35 MPa** | miss (direction right, size larger) | 2.476 MPa at the start, trace not digitised | - |
| L16 | inventory | constant | **184.2649 kg constant** | hit | - | - |
| L17 | RCCS + heads | 130-160 kW | **144.7 -> 133.3 kW** | hit | - | - |
| L18 | bed upflow | 0.01-0.1 kg/s | **0.018-0.092 kg/s** | hit | - | - |

**The quantities to quote** are L1-L6 (the shutdown: set by the stored heat
and the feedback, where the known mismatches act in a stated direction),
L8/L9/L11 (re-criticality and long-term power, read with s.6's caveats).
L7 is model-internal (no measurement below ~1e-3); L13-L18 have no
measurement here.

**Reading the short term.** The model falls ahead of the test for the
first minute (-0.10 at 10 s, -0.15 at 30 s) and then lies on it from
~150 s: P(200 s) 0.049 against 0.047, 1 % at 350 s against 335 s. That is
the shape M5 predicts: the model stops the forced flow at the trip, the
test's blower coasted to 0.78 of its speed at 12 s before the baffle
closed, so the fuel's heat-up starts ~10-15 s later in the test. Shift the
model by that and the two curves overlay; nothing was shifted.

**Reading the long term.** The re-criticality comes **1123 s late**, where I
predicted it early. M3 (no xenon) and M2 (a cold lower core, a weaker
circulation) were expected to pull it earlier than measured; M4 (no source)
the other way. The minimum the model reaches, 1.0e-9 of the pre-trip
power, is ~23 e-folds below the 1 % level, and the climb back from it
takes ~2000 s of the return (1.0e-9 at +3336 s to 1 % at +5338 s): **M4,
the missing neutron source, dominates this miss.** `nee_soon`'s RZ-BASE
held its subcritical floor at ~4e-8 with the Am-Be source (README s.1),
and its SRC-OFF ablation came back 1110 s later than RZ-BASE, the same
size as the miss here. Not tested here (adding a source is a model change
with its own record). The first peak is lower than measured (18 % against
25 %), not higher as SRC-OFF's was in `nee_soon` (123 %): the plant model's
loop and reflectors damp it differently, unexplained.

The long-term power, 144 kW against ~180 kW (-21 %), is the heat-sink
balance (RCCS + heads 133 kW at 3 h, the loop floor ~6 kW, minus decay
39 kW, plus the core's stored heat): the same direction as `nee_soon`'s
~80 kW short sink (its RZ-BASE late power 109 kW), smaller here because
this vessel is hotter (RCCS 145 against 111 kW at the trip, M1/M2).

**The centre fuel (L14)** was the clearest reasoning error: the pressurised
circulation carries the hot bottom's heat **up through the centre**, so the
centre heats far more with it (+129 K) than without (+52 K, DLOFC).
`rz_tier_dlofc.md` stage 6 already said this ("the circulation had been
carrying the hot bottom's heat up through the core's centre"); I did not
use it.

### 5.2 The one-node ablation

| # | Predicted | Model | Verdict |
|---|---|---|---|
| O1 | slower fall, does not reach 1 % | **faster** in relative terms (0.864 / 0.577 / 0.322 / 0.163 at 10 / 30 / 60 / 100 s); **1 % at 327 s** | miss on both |
| O2 | no distinct re-criticality, 0.15-0.30 MW | **25.8 % at 1151 s**, back above 1 % at 964 s (from a 1.2e-3 minimum at +708 s), damped to **0.495 MW (0.086)** | miss on both |
| O3 | pressure rising | **2.37 -> 5.14 MPa** | hit in direction (s.4.3) |

The one-node tier comes back **3250 s earlier** than measured and settles
**+59 %** above the measured relative power: its single bed node is not
subcritical for long (the minimum is 1.2e-3, not 1e-9), because the whole
bed cools together through a passive path that carries ~0.57 MW at 3 h,
four times the R-Z core's RCCS duty. The R-Z tier's resolved core (a hot
centre that keeps heating while the edge cools) is what makes the long
subcritical period at all; that is the ablation's finding.

### 5.3 The ATWS DLOFC (pressure state on)

| # | Predicted | Model | Verdict |
|---|---|---|---|
| D1 | within +-0.03 of 0.886 / 0.584 / 0.33 / 0.134 / 0.017 | **0.891 / 0.592 / 0.336 / 0.136 / 0.018** | hit |
| D2 | 1 % at 250-330 s | **359 s** | miss (+29 s) |
| D3 | back above 1 % at 1800-3500 s | **2391 s** | hit |
| D4 | first peak 5-25 % | **13.8 % at 2636 s** | hit |
| D5 | long term 0.015-0.035, below the LOFC | **0.0235 (80 kW)**, against 0.0424 | hit |
| D6 | 0.1013 MPa held | **0.101324 MPa** from +40 min (after stop 1's correction) | hit |

Depressurised against pressurised, same core and same opening: the
depressurised core **returns 2947 s earlier** (no circulation to carry the
bottom's heat up into the top reflector and the centre: the core's
power-weighted temperatures fall sooner), with a **smaller first peak**
(13.8 against 18.4 %) and **lower long-term power** (80 against 144 kW: the
helium at 1 bar carries no heat, so the decay heat leaves by conduction and
radiation alone and the core sits hotter at the centre, 1159 K at 3 h
against 1049 K). Both directions are those of `nee_soon`'s NC-OFF ablation.

## 6. What the mismatches imply

- **Opening (M1) and the unsteady plant (M2, gh:#2040):** the trip happens
  from 3.39 MW, the test's power, but at 1.84 MPa and a 317 K core inlet
  instead of 2.476 MPa and 485 K. The short term is insensitive to that
  (it lies on the measurement after ~150 s). The long term is not: the
  cold lower core is a heat sink after the trip, the gas is 26 % less dense
  at the trip, and the pressure then climbs to 3.35 MPa (M6), so the
  circulation strength varies through the transient in a way the test's
  did not. Until the plant opens steady (gh:#2040), the re-criticality
  time is a comparison with a different plant state.
- **Xenon off (M3, gh:#2039):** would move the return **later** (in
  `nee_soon`, xenon on is ~1070 s later than off). The model is already
  1123 s late, so turning xenon on would widen this miss unless the source
  (M4) is added too. Xenon off is therefore **not** what makes this run's
  re-criticality time; with the source absent, the subcritical floor is.
  Both should be on before the re-criticality time is read as evidence
  about the core.
- **No neutron source (M4):** the leading cause of the late return (s.5.1).
- **Instant flow stop (M5):** explains the first minute's -0.10 to -0.15.
- **Loop floor through adiabatic CVs (M6):** a 6-29 kW sink on the core
  after the trip and a pressure rise to 3.35 MPa (R-Z) or 5.14 MPa
  (one-node). The real plant's loop has metal walls and a closed baffle.
  Recorded as a defect of the trip model: gh:#2053.

**Does any of them invalidate the comparison?** The short term: no. The
re-criticality time and the long-term power: they are measured, but they
are not evidence for or against the core model until M2 and M4 are fixed
and M3 is switched on; they are recorded as misses, not explained away.

**Not done, stated:** no thermocouple comparison (s.1); no mesh or time
step study for these runs; one opening. Nothing here was tuned, and no
test pins any number in this record.

**Suite (2026-12-03, after `887fc8618`):** `cargo test --release -p
outram-park-digital-twin-engine --example htgr_sim_v1`: **348 passed,
0 failed, 28 ignored** (346 before; the two new tests are
`a_headless_lofc_run_trips_the_circulator_and_keeps_the_rods_and_the_pressure`
and `a_cooling_drained_primary_draws_cavity_gas_in_and_holds_the_cavity_pressure`).
