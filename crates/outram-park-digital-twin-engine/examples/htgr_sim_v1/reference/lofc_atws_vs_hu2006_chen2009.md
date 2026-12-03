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
