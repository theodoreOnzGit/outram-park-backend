# The R-Z core tier and its first DLOFC (gh:#2033)

> Research, education and V&V only. Not for licensing, operation or
> safety decisions. AI draft, unreviewed. **`htgr_sim_v1` is not in
> validation** (engine `AGENTS.md`): everything here is a first
> measurement of a new tier, not a validation, and no published number is
> a target.

## What the tier is

`ReactorModelKind::RzPorous` (`physics/reactor_model/rz_porous.rs`) puts the
workspace's transient R-Z HTR-10 core in the plant in place of the one-node
bed. Nothing in it is new physics:

| Part | Where | Role here |
|---|---|---|
| Transient R-Z solid, quasi-steady porous gas with buoyancy, lagged fuel and dummy-pebble nodes, reflectors, barrel, RPV, cavity, RCCS | `outram_foam_appbuilder_lib::htr10_rz::Htr10RzTransientCore` | the core |
| Loop interface, sub-cycling at its own step | `tampines::htr10_primary_loop::RzPorousCore` | power in; flow, inlet temperature, pressure as the boundary |
| Coupling pattern | `nee_soon::htr10_th_transient::CoupledTransient` | copied |
| V&V of the core itself | `crates/nee_soon/verification_and_validation/htr10_rz_transients/README.md` | inherited, not repeated; its Sec 5 holds the geometry drawings |

Options: `nee_soon`'s `RZ-BASE` (`TransientCoreOptions::htr10_lofc`: the
as-run 2005 LOFC core, Tab 2.56 power shape, 20 cm cells), a 1 s core step
throughout, the solid's linear tolerance tightened to 1e-14 (Stage 3).

**The coupling** (stages 2 and 4):

- Power in: the kinetics' `f_prompt P + P_decay`.
- Boundary: the loop flow, the core-inlet (RPV-annuli CV) temperature and
  `HtgrPlant::primary_pressure`, so a DLOFC depressurises the core gas.
- Back: `h_out = h_in + c_p,RZ (T_out - T_in)`, the R-Z gas's own enthalpy
  rise.
- The plant's `CoreToRccsPath` is not stepped: the R-Z mesh owns the
  reflectors, RPV and RCCS.
- The kinetics fuel node is bypassed (maintainer, stage 4): Doppler reads
  the R-Z power-weighted fuel zones, re-synced once per R-Z step and carried
  adiabatically between; the moderator term reads the R-Z power-weighted
  pebble graphite. Coefficients and design-point references are unchanged.
- **Counted twice, stated:** the RPV-annuli and riser gas is both the plant's
  RPV-annuli CV (inventory and delay) and the R-Z's quasi-steady inlet chain
  (no inventory). No energy is counted twice; the path appears twice.

How to run it: `cargo run --release --example htgr_sim_v1 -- --headless
<steps> <sample_every> --tier rz [--dlofc-scram-at <s>]`. The live trend log
(one row per plant second) gains `rccs_mw`, `centre_fuel_k` and
`bed_upflow_kg_s`; on this tier `bed_k` is the volume-mean pebble
temperature of the heated bed and `peak_kernel_k` the hottest fuel-zone
node.

## Stage 1 (compiled): the tier exists; the default is unchanged

`ReactorModel` went from `Copy` to `Clone` (the R-Z core owns a mesh); the
corrector loop clones the core at the start of the step and restores the
clone on later correctors. The default tier is still `OneNodePorousMedia`.

## Stage 2 (coupling): the plant opens at a steady state

**First attempt, recorded because it failed.** Opened at the R-Z steady
state of the nominal design point (10 MW, 4.3 kg/s, 250 degC, 3.0 MPa), the
R-Z fuel sat at 906 K, below the feedback reference, while the opening rods
(0.45) are worth +6.3 $. The first plant test went prompt critical: **96 MW
and an R-Z fuel of 1676 K after 1 s.** The one-node tier meets the same
problem by opening its bed hot at a measured temperature (gh:#970).

**The opening now** (`HtgrPlant::new_rz_porous`): the power whose R-Z
steady state makes the net reactivity zero at the opening rods and flow,
solved by regula falsi on the power. Nothing is fitted: the rods are the
input, the power is what the physics returns.

Gates, `physics::reactor_model::rz_porous::tests::the_rz_tier_opens_at_a_steady_state`
and `physics::tests::the_plant_opens_at_a_steady_state_on_the_rz_tier`
(2026-12-01):

| Quantity | Measured |
|---|---|
| Design point (10 MW, 4.3 kg/s, 250 degC in) held 20 s: (gas + RCCS) / P | 1.000000; feedback drift < 3e-6 K |
| ... outlet, RCCS + heads | 964.32 K (691 degC); 145.0 kW |
| ... power-weighted fuel, bed mean, hottest fuel zone | 905.87 K; 889.02 K; 1191.01 K |
| Plant opening, rods 0.45 at 1.29 kg/s: rods worth | +6.3163 $ |
| ... critical power, net reactivity | **6.0155 MW**, -2.3e-8 $ |
| ... outlet, RCCS + heads | **1392.91 K (1119.8 degC)**; 186.74 kW |
| ... power-weighted fuel, moderator, bed mean | 1287.62 K; 1277.99 K; 1269.63 K |
| ... hottest fuel zone | **1889.56 K = 1616.4 degC** |
| ... (gas + RCCS) / P | 1.00000072 |
| After 1 s: R-Z clock (one R-Z step per plant second, not two) | 1.0 s to 1e-12 |
| ... Doppler sawtooth: node held over the 1 s R-Z step minus the R-Z fuel | +1.77 K (~0.024 $ at the opening coefficients), removed at the next resync |
| ... two plants stepped alike | bit-identical |

> **The plant-opening rows above are SUPERSEDED by Stage 6** (2026-12-01):
> the plant now opens at the cited 3315 kW with the rods solved (0.616106),
> not at the power the GUI's rods 0.45 hold. The design-point rows stand.

**Reading it.** The opening commands put 6 MW through 30 % of rated flow,
so this is a hot plant: the R-Z core's mixed outlet is 1120 degC, against
the HTR-10 design 700 degC and the one-node tier's ~940 degC at the same
commands (gh:#208; the one-node bed sends part of the power to its passive
path and has no radial shape). **The hottest fuel zone opens above the
1600 degC TRISO limit.** That is a statement about the GUI's opening
commands on a core that resolves its power shape, not a defect found in the
tier, and it is the first thing the maintainer should look at in stage 6.

## Stage 3 (energy ledger)

`physics::tests::the_whole_plant_conserves_energy_on_the_rz_tier`: 60 s at
the opening commands, then 60 s of `Scenario::DlofcScram`. The ledger adds
the R-Z core's stored energy (with its sub-cycling buffer), its RCCS + heads
duty, and a named `core_gas_split` (what the R-Z solid gave its gas minus
what the plant's helium carried out of the core: the R-Z core's explicit-gas
coupling plus the held outlet between R-Z steps).

| Run | accumulated residual / source | worst step, normal | worst step, DLOFC | core gas split / source |
|---|---|---|---|---|
| solid linear tolerance 1e-12 (the R-Z default) | 3.04e-10 | 3.06e-10 | **3.04e-9 (fails the 1e-9 gate)** | -1.28e-3 |
| Picard 1e-8 K instead of 1e-6 K | 3.04e-10 | 3.06e-10 | 3.04e-9 (no change) | -1.28e-3 |
| **linear tolerance 1e-14** | **2.71e-11** | **2.22e-11** | **7.43e-10** | -1.28e-3 |

> Not re-measured since `8b82f1ded` (the stage 6 opening) and `9d47d9955`
> (the drained blowdown); the gate still passes in the normal suite
> (2026-12-01, 336 passed). Pending validation work.

Diagnosis of the first row: the whole residual was the R-Z core's own
closure (~6e-3 J on a 1 s step of ~1 MJ), not a seam. The procedure was
tightened (`PLANT_RZ_LINEAR_TOLERANCE`), the gate was not moved. The split
is 0.13 % of the source over the 2 minutes: reported, not gated.

## Stage 5: the DLOFC on the R-Z tier

### Prediction, written and committed before the run (2026-12-01)

**The run.** `--headless 42000 600 --tier rz --dlofc-scram-at 600`: 600 s at
the opening commands from the critical opening (the delayed bank opens
empty, so the power first falls and refills; not plant behaviour), then the
design-basis DLOFC (rupture at 600 s, circulator trip, blowdown, scram
7.06 s later) for one hour, watched live through the trend log.

**The physics I expect.** After the trip, fission collapses to the decay
heat within a minute; the blowdown takes the gas to ~1 MPa, so the in-vessel
natural circulation, which scales with density, is weaker than in
`nee_soon`'s pressurised LOFC. The core then has only conduction and
radiation to its reflectors. The forced-flow profile is far from flat: the
gas left the bottom of the bed at ~1390 K and entered the top at 523 K, so
the hottest fuel sits low in the core, and the power density peaks higher
up. With the gas stopped, each region's heat stays where it is generated:
the cooler upper and central regions heat, the hot bottom stops being fed by
hot gas and loses heat downward and outward.

| # | Prediction | Magnitude | Probability |
|---|---|---|---|
| P1 | Fission falls below the decay heat within 60 s of the rupture | - | 95 % |
| P2 | The hottest fuel zone **falls** in the first 2 min, as the fuel-to-pebble offset of a 6 MW core collapses | -50 to -250 K | 75 % |
| P3 | The hottest fuel zone keeps **falling** over the hour (the hot spot is the forced-flow one, at the bottom, and cools), the shape of the Yanhua et al. curve | -100 to -350 K at 1 h | 60 % |
| P4 | The **centre** fuel (axis, mid-height) **heats** after its initial drop: decay heat with no forced cooling, far from any sink | +20 to +150 K over the hour from its post-trip minimum | 65 % |
| P5 | The bed's volume-mean pebble temperature stays bounded | within +-100 K of its pre-trip value at 1 h | 80 % |
| P5b | ... and falls rather than rises (heat moves into the reflectors faster than decay heat replaces it once decay < ~0.2 MW) | - | 55 % |
| P6 | Decay heat exceeds the RCCS + heads duty early, then falls below it | decay above RCCS for the first 5-20 min | 80 % |
| P6b | Decay heat | 0.35-0.45 MW at +10 s, 0.18-0.25 MW at +10 min, 0.10-0.16 MW at +1 h | 85 % |
| P6c | RCCS + heads duty barely moves in the hour (the RPV responds over hours) | 170-240 kW throughout | 75 % |
| P7 | Primary pressure | 3.0 MPa falling to 0.85-1.05 MPa within the first minutes | 90 % |
| P8 | Bed natural-circulation upflow after the blowdown | 0.003-0.05 kg/s (`nee_soon` LOFC at 2.5 MPa: 0.04-0.093 kg/s) | 60 % |

**What would make me stop the run (fishy):** a ledger residual above 1e-9
of a step; a temperature moving against its heat balance (the bed mean
rising while RCCS exceeds the decay heat and no stored heat flows in from
the reflectors); an RCCS duty above the decay heat plus what the vessel
can give up; the hot spot rising by hundreds of K in minutes; a non-finite
outlet; any R-Z solver error.

**The comparisons I will make, uncalibrated.**

- `nee_soon`'s `RZ-BASE` LOFC record (pressurised, ATWS, 3.3 MW, 2.48 MPa):
  the same core model in a different transient, so the comparison is of
  orders and directions: RCCS + heads (111 kW at 0, 102 kW at 3 h there),
  the upflow (0.04-0.093 kg/s there).
- Yanhua, Zhipeng & Han (2022), *Nucl. Eng. Des.* 397, 111958
  (`htr10_dlofc_reference_curve.csv`): **HTR-10 operating at a higher outlet
  temperature, not the as-built 700 degC plant**, and `htgr_sim_v1`'s
  opening point is not the as-built plant either. A qualitative reference
  for the shape of the peak fuel temperature only (1392.7 degC at 0 falling
  ~100 K in the first 22 min and ~220 K by 1.4 h); never a target, nothing
  calibrated to it.

### Results (2026-12-01, after the prediction was committed in `000b5cd55`)

> **SUPERSEDED 2026-12-01 by Stage 6** (below): these runs opened at the
> rods-in critical state (6.07 MW, hottest fuel zone 1616 degC), which
> stage 6 replaced with the cited 3315 kW opening. **Superseded also** by
> `55c86e975` (gh:#2019/#2034 item 6, merged into this branch the same
> day): the DLOFC blowdown now drains the primary to the cavity
> (0.161 MPa at +120 s, 0.1013 MPa held), where these runs bottomed at
> 0.866 MPa and recovered to 1.08 MPa. The R-Z gas takes
> `primary_pressure()` as its boundary, so every row moves. Kept as the
> record of that opening and that blowdown; its numbers do not describe
> the default plant.

**Run 1, stopped by the model at +65 s.** As the blowdown took the gas below
1 MPa (0.994 MPa), the R-Z core refused its own helium properties: *"KTA
helium fits cover 10-100 bar and 293-1773 K; got 9.94 bar, 675 K"*
(`htgr_closures::helium::KtaHelium`, the TECDOC-1694 Table 2.8 range). The
reused core could not represent a depressurised DLOFC at all. Rows up to
the stop were the same as run 2's below.

**The correction** (not a clamp): `KtaHelium::new_down_to_1_bar`, the same
fits accepted down to 1 bar, **checked against CoolProp** at 1-9.9 bar over
300-1700 K (`tests::the_extension_below_1_mpa_matches_coolprop`): worst
density 7.6e-5, viscosity 0.41 %, conductivity 1.45 %, closer than inside
the table range (the ideal-gas limit). The R-Z gas uses it; results inside
10-100 bar are unchanged bit for bit, so `nee_soon`'s record (25 bar) does
not move. **Accepted by the maintainer, 2026-12-01** (gh:#2033 comment
7305987274).

**Run 2, complete:** `--headless 42000 600 --tier rz --dlofc-scram-at 600`,
watched live through the trend log (every 10 s through the trip, then
every 2-4 min). Nothing fishy stopped it: every trend moved the way its
heat balance said. The whole-plant ledger over the 4200 s closed to
**-2.24e-11** of the 4.04 GJ source.

| t after rupture | fission | decay | RCCS + heads | hottest fuel zone | centre fuel | bed mean | core outlet | pressure | bed upflow |
|---|---|---|---|---|---|---|---|---|---|
| -10 s | 6.071 MW | 0.399 MW | 0.185 MW | 1889.2 K | 1503.2 K | 1268.7 K | 1389.7 K | 3.000 MPa | 0 |
| 0 | 6.072 | 0.399 | 0.185 | 1889.3 | 1503.2 | 1268.7 | 1389.7 | 2.991 | 0 |
| +10 s | 0.280 | 0.352 | 0.185 | 1891.8 | 1507.9 | 1273.1 | 1202.6 | 2.231 | 0.0175 kg/s |
| +30 s | 0.076 | 0.253 | 0.185 | 1885.5 | 1504.0 | 1272.8 | 1219.4 | 1.428 | 0.0064 |
| +1 min | 0.032 | 0.215 | 0.185 | 1881.2 | 1502.0 | 1272.0 | 1223.4 | 1.012 | 0.0019 |
| +2 min | 0.008 | 0.183 | 0.185 | 1876.2 | 1500.9 | 1270.2 | 1217.7 | 0.873 | 0.0010 |
| +5 min | 0.0005 | 0.150 | 0.184 | 1865.1 | 1502.3 | 1264.9 | 1196.9 | 0.871 | 0.0013 |
| +10 min | 0 | 0.130 | 0.184 | 1848.3 | 1505.0 | 1257.1 | 1168.1 | 0.888 | 0.0020 |
| +20 min | 0 | 0.109 | 0.183 | 1819.5 | 1509.7 | 1243.5 | 1123.8 | 0.928 | 0.0037 |
| +30 min | 0 | 0.098 | 0.182 | 1794.3 | 1514.2 | 1231.6 | 1090.2 | 0.968 | 0.0054 |
| +40 min | 0 | 0.090 | 0.181 | 1771.1 | 1518.5 | 1220.8 | 1063.3 | 1.007 | 0.0072 |
| +50 min | 0 | 0.084 | 0.181 | 1749.0 | 1522.7 | 1211.0 | 1041.0 | 1.045 | 0.0090 |
| +1 h | 0 | 0.079 | 0.180 | 1727.5 | 1526.4 | 1202.0 | 1022.1 | 1.083 | 0.0107 |

Other measured points: the hottest fuel zone peaks at **1893.2 K (1620 degC)
at +8 s** and falls below 1600 degC at +167 s; the centre fuel reaches its
minimum, 1500.9 K, at +126 s; the decay heat falls below the RCCS duty at
**+116 s**; the pressure bottoms at 0.866 MPa at +172 s, then rises as the
readout's gas volumes warm (the core inlet CV heats from 330 to 412 K at
the 0.01 kg/s floor).

**Prediction against result.**

| # | Predicted | Result | Verdict |
|---|---|---|---|
| P1 | fission below decay within 60 s | below at +10 s | hit |
| P2 | hottest zone falls 50-250 K in 2 min | **rose 4 K to +8 s, then fell 13 K by +2 min** | **miss**: the fuel-to-pebble offset of the hottest cell is small (its power density is low: the hot spot is the forced-flow one, low in the core) |
| P3 | hottest zone keeps falling, -100 to -350 K at 1 h | -162 K | hit |
| P4 | centre heats +20 to +150 K from its minimum | +25.5 K (1500.9 -> 1526.4 K), still rising ~6 K per 10 min | hit, at the low end |
| P5 | bed mean within +-100 K at 1 h | -66.7 K | hit |
| P5b | bed mean falls | falls throughout (after +4 K at +10 s) | hit |
| P6 | decay above RCCS for 5-20 min | **for 116 s** | **miss** |
| P6b | decay 0.35-0.45 / 0.18-0.25 / 0.10-0.16 MW at +10 s / 10 min / 1 h | 0.352 / **0.130** / **0.079** | hit / **miss** / **miss**: I overestimated the decay heat; the model's 2.1 % at 10 min and 1.3 % at 1 h of 6.07 MW are the ANS fit's values for a long irradiation |
| P6c | RCCS 170-240 kW throughout | 185 -> 180 kW | hit |
| P7 | 0.85-1.05 MPa within minutes | 0.866 MPa at +172 s | hit |
| P8 | upflow 0.003-0.05 kg/s | 0.001-0.002 kg/s for the first 10 min, 0.011 kg/s at 1 h | **partly a miss**: lower than predicted early |

**Reading it.** The tier shows what the one-node bed could not (gh:#208):
**the centre of the core heats while the bed as a whole cools**, here
+25.5 K at the centre against -66.7 K of the mean over the first hour. The
magnitude is a third of #208's flat-bed scratch check (+75 K), which started
from a uniform 1030 degC bed held against a 620 degC edge; here the centre
starts 230 K above the bed mean, in a resolved forced-flow profile, so it
has less to gain. The hottest fuel is not at the centre: it is the
forced-flow hot spot low in the core (1889 K, against 1503 K at the
centre), and it cools steadily once the gas stops carrying heat down to it.
Over the hour the vessel loses more than the decay heat (RCCS 0.18 MW
against 0.08-0.18 MW), so the core gives up stored heat; nothing in the
rows runs against its heat balance.

**Uncalibrated comparisons.**

- **`nee_soon` `RZ-BASE`** (the same core model in a pressurised LOFC ATWS
  from 3.3 MW at 2.48 MPa; V&V README Sec 9): RCCS + heads 111 kW at 0 and
  102 kW at 3 h there, **185 -> 180 kW** here. The vessel here is hotter (a
  6 MW core at 1120 degC outlet against 3.3 MW at 636 degC). Bed upflow
  0.04-0.093 kg/s there, **0.001-0.011 kg/s** here: buoyant flow through a
  porous bed scales roughly with the square of the gas density, and the
  density here is about 2.5 to 2.9 times lower (0.87-1.08 against 2.48 MPa),
  which predicts a factor of 6-8; the measured ratio is 4-90 and narrows as
  the pressure readout recovers. Directions agree; no number here is
  compared for agreement.
- **Yanhua, Zhipeng & Han (2022)**, *Nucl. Eng. Des.* 397, 111958, the
  Plant page's DLOFC curve: **HTR-10 operating at a higher outlet
  temperature, not the as-built 700 degC plant, and not this simulator's
  opening point (6 MW at 30 % flow, 1120 degC outlet) either.** Shape only:
  both peak fuel temperatures fall monotonically from the start of the
  DLOFC, and both are still falling at 1 h (reference about -175 K at 1 h
  from 1392.7 degC; here -162 K from 1616 degC). The reference falls faster
  in its first 20 min (-98 K against -70 K here). Nothing is calibrated to
  it and it is not a target.

**What this does not show.** One case, one mesh (20 cm), one R-Z step
(1 s). The opening is not the as-built plant: the GUI's opening commands
put 6 MW through 30 % flow, and the hottest fuel zone starts at 1616 degC,
above the TRISO limit, before anything happens. The ATWS DLOFC
(`--dlofc-at`) was not run. The pressure is still a readout, not a state of
the helium CVs (#1721); the R-Z gas follows it.

## Stage 6: the opening state, then R-Z as the default tier

**Maintainer decision, 2026-12-01** (gh:#2033 comment 7305987274): fix the
opening state, from literature and upstream and not by tuning to a
temperature, then make the R-Z tier the default.

### Why the tier opens at 6.07 MW and 1616 degC (diagnosis, before any change)

- **The power is set by the rods, and the rods are a demonstration choice,
  not an operating point.** `GUI_INITIAL_ROD_INSERTION = 0.45` was hard-set
  by the maintainer (2026-09-27) "so the simulator opens with enough bank
  withdrawn to demonstrate shutdown on an ATWS"; its doc says it "holds no
  particular power" and was never bisected at the opening flow. Against the
  cited bank (`control_rods`, 15.24 % dk/k) it commands +6.32 $. The R-Z
  opening (`new_rz_porous_critical_at`) returns the power whose feedback
  cancels that: 6.02 MW. The one-node tier settles at the same rods at
  6.08 MW (2026-10-01 headless check in `physics/mod.rs`), so this is not
  an R-Z artefact.
- **The outlet then follows from the energy balance alone**: 6 MW through
  the maintainer's 1.29 kg/s (30 % of rated, the 2003 LOFC/ATWS test's
  part-load flow) is `6.0e6 / (1.29 x 5193) = 896 K` of rise on a 523 K
  inlet. No shape or closure choice moves that.
- **The power shape is the 3 MW LOFC map** (TECDOC-1694 Tab 2.56), applied
  at 6 MW. The level is normalised, so the shape does not set the power;
  but it is the map of the 3.3 MW as-run test state, and is consistent only
  near that state. The 10 MW FPIC map (Tab 2.6, `PowerShape::FpicTab26`,
  already in `outram_foam_appbuilder_lib::htr10_rz`) belongs to rated flow
  and rated power, neither of which is the opening.

### The corrected opening (chosen before measuring)

The opening is the **HTR-10 LOFC/ATWS test's initial power**, the state
the reused core and its power map were built for: **3315 kW** ([J09] Tab 2,
as `nee_soon`'s `RZ-BASE` takes it, D4), at the maintainer's opening flow
**1.29 kg/s** and the plant's own inlet (250 degC) and pressure (3.0 MPa),
with the **Tab 2.56 shape** (unchanged: it is that test's map). The rods
become the output: the insertion whose external reactivity cancels the
feedback of that R-Z steady state (bisection on the cited bank curve,
`control_rods::external_reactivity_dollars`). Nothing is fitted to a
temperature: the power is a cited test value, the rod position is solved.

Stated mismatch: the as-run flow in `nee_soon` is 1.457 kg/s at 212 degC
inlet and 2476 kPa (D4); the plant keeps the maintainer's 1.29 kg/s and its
own 250 degC / 3.0 MPa, so this is the test's power, not its whole state.

### Prediction, written before the change (2026-12-01)

| Quantity | Predicted | Reasoning |
|---|---|---|
| Core outlet | 960-1010 K (690-735 degC) | `523 + (3.315 - ~0.15 RCCS) MW / (1.29 x 5193)` = 995 K |
| Hottest fuel zone | 1230-1350 K (960-1080 degC), **below 1600 degC by > 500 K** | offset above outlet ~500 K at 6 MW, roughly linear in power at a fixed flow |
| Power-weighted fuel | 900-1000 K | 1288 K at 6 MW, rise over inlet scaled by 3.3/6 |
| Bed mean | 880-980 K | as the fuel |
| RCCS + heads | 120-170 kW | 187 kW at 6 MW from a hotter vessel; `nee_soon` 111 kW at 3.3 MW and 212 degC inlet |
| Critical rod insertion | 0.58-0.68 | +6.32 $ at 0.45; the feedback near the ~950 K reference is near zero, so the rods must give ~0 $ |
| Net reactivity, (gas + RCCS) / P | 0 to 1e-6 $; 1 to 1e-6 | as stage 2 |

### Result (2026-12-01, after the prediction above was committed in `9d004717d`)

`HtgrPlant::new_rz_porous_at_power`, measured by
`physics::tests::the_plant_opens_at_a_steady_state_on_the_rz_tier`:

| Quantity | Predicted | Measured | Verdict |
|---|---|---|---|
| Core outlet | 960-1010 K | **995.92 K (722.8 degC)** | hit |
| Hottest fuel zone | 1230-1350 K | **1268.18 K (995.0 degC)**, 605 K under the TRISO limit | hit |
| Power-weighted fuel | 900-1000 K | 936.35 K | hit |
| Bed mean | 880-980 K | 927.42 K (moderator 931.70 K) | hit |
| RCCS + heads | 120-170 kW | 146.68 kW | hit |
| Critical rod insertion | 0.58-0.68 | **0.616106** (rods -0.4297 $) | hit |
| Net reactivity; (gas + RCCS) / P | 0 to 1e-6 $; 1 to 1e-6 | 1.1e-15 $; 1 - 1.1e-7 | hit, after the procedure fix below |

**One procedure fix, the gate not moved.** At the R-Z model's default
steady tolerance (1e-4 K) the cold steady solve at 3.315 MW closed its heat
balance to 1 - 1.23e-6, outside the 1e-6 gate (the stage 2-5 opening passed
at 7.2e-7 only because its last regula-falsi solve was warm-started). A
warm restart reached 1 - 1.06e-6; 1e-6 K did not converge in 400 outer
passes; **1e-5 K** (`PLANT_RZ_STEADY_TOLERANCE_K`) closes to 1 - 1.1e-7.
The design-point check (`the_rz_tier_opens_at_a_steady_state`) is
unchanged to the printed digits (outlet 964.32 K, hottest zone 1191.01 K).

**After 1 s** (same test): power 0.218 MW. The delayed bank opens empty
(engine `AGENTS.md`: fine, not raised), so the power falls first and
refills over the first ~10 min; the Doppler sawtooth is +1.06 K.

### The default switch

`ReactorModelKind::default()` is `RzPorous`; `HtgrPlant::new()` (and
`Default`), `PlantRuntime::new()`, the GUI's and the web page's plant and
the headless mode with no `--tier` open the R-Z core at its cited power,
with the GUI's rod slider and the headless controls at the solved rods
(`PlantControls::opening_for`). The one-node bed is the explicit ablation:
`HtgrPlant::new_one_node()`, `--tier one-node`. Pinned by
`physics::tests::the_r_z_core_is_the_default_tier`. **No existing record
moved:** every test that called `HtgrPlant::new()` before the switch was
measured on the one-node plant and now calls `new_one_node()`; the
committed headless fixtures (`headless::run`, `run_with_peak`, `dump_cvs`)
stay on the one-node plant (regenerating them on the R-Z tier is
validation work, held). Not done: the `--twin` plant (`twin.rs`) stays on
the one-node bed; the xenon channel is still off by default on every tier
(`HtgrKinetics::enable_xenon_at_equilibrium` is test-only), so an ATWS
re-criticality here has no xenon to delay it.

## Stage 6 transients on the corrected opening

### Prediction, written and committed before the runs (2026-12-01)

Both runs: `--headless 42000 600` on the default (R-Z) tier, 600 s at the
opening (the empty delayed bank refills; not plant behaviour), the rupture
at 600 s, one hour after it, watched live through the trend log. The
pre-trip state should be close to the opening: 3.3 MW, hottest zone
~1268 K, outlet ~996 K.

**A. Design-basis DLOFC, scram 7.06 s after the rupture (`--dlofc-scram-at 600`).**
Scaled from the superseded 6 MW run by the power (decay heat in
proportion, the hot spot's excess over the bed mean 341 K here against
620 K there):

| # | Prediction | Magnitude | Probability |
|---|---|---|---|
| A1 | fission below decay | within 60 s | 95 % |
| A2 | decay heat | 0.17-0.22 MW at +10 s, 0.06-0.08 MW at +10 min, 0.035-0.05 MW at +1 h | 85 % |
| A3 | decay falls below RCCS + heads | at +10 to +90 s | 80 % |
| A4 | hottest fuel zone | rises 0-5 K to ~+10 s, then falls: -5 to -25 K at +2 min, -15 to -45 K at +10 min, **-50 to -130 K at +1 h** | 65 % |
| A5 | centre fuel | heats from its post-trip minimum by +5 to +40 K over the hour | 60 % |
| A6 | bed mean | falls throughout after the first seconds: -40 to -100 K at +1 h | 70 % |
| A7 | RCCS + heads | 120-160 kW, slowly falling | 80 % |
| A8 | pressure | 3.0 MPa -> 0.85-0.95 MPa minimum by +2-4 min, then a slow rise (warming readout volumes) to 0.9-1.1 MPa at +1 h | 80 % |
| A9 | bed natural-circulation upflow | 0.0005-0.01 kg/s | 60 % |

**B. ATWS DLOFC, no scram (`--dlofc-at 600`).** The circulator trips and
the primary blows down; only the temperature feedback acts on the power
(-1.4e-4 /K isothermal, ~0.019 $/K).

| # | Prediction | Magnitude | Probability |
|---|---|---|---|
| B1 | power-weighted fuel rises after the trip, until the feedback cancels the reactivity | +10 to +40 K by +2 min | 70 % |
| B2 | fission falls below 10 % of the pre-trip power | by +2 to +5 min | 80 % |
| B3 | hottest fuel zone (the forced-flow hot spot, low in the core) | +0 to +30 K at +2 min, then falls; -20 to -100 K at +1 h | 60 % |
| B4 | the power does not stay at zero: with no xenon and RCCS above the decay heat the core cools and returns critical at a low level | fission 0.02-0.15 MW at +1 h; fission + decay within 50 % of the RCCS duty | 60 % |
| B5 | bed mean | within +-40 K of pre-trip at +1 h (the power follows the heat removal) | 65 % |
| B6 | centre fuel | heats +10 to +80 K over the hour | 60 % |
| B7 | RCCS + heads | 120-170 kW | 80 % |
| B8 | pressure | as A8 | 80 % |
| B9 | power peak after the trip | none above the pre-trip power by more than 5 % | 85 % |

**Fishy, for both (stop the run):** a step ledger residual above 1e-9; the
bed mean rising while RCCS exceeds decay + fission with no stored heat
coming in; an RCCS duty above what the vessel can give up; the hot spot
rising by hundreds of K in minutes; a non-finite value; an R-Z solver
error; in B, a power excursion above the pre-trip power.

### Pre-merge runs, stopped and superseded (2026-12-01)

Both runs above were started on `8b82f1ded`, before `origin/develop` was
merged. The scrammed run completed (ledger -2.39e-3 J on a 2.24 GJ source,
-1.1e-12; nothing fishy; hottest zone 1268.45 -> 1217.72 K at +1 h, centre
1051.2 -> 1093.2 K, bed mean 926.74 -> 899.65 K, pressure minimum
0.863 MPa at +180 s). The ATWS run was **stopped at t = 3244 s** (+44 min),
not for its physics (fission had fallen to 1.2 kW; nothing ran against its
heat balance) but because the merge changed the blowdown. Both are
superseded by the reruns below; the scratch trend logs are not kept.

What the pre-merge pre-trip state showed, and which carries over: the
plant is not steady at 600 s. The core opened steady at a 523 K inlet,
but the steam generator draws 4.5 MW against 3.6 MW of core power and
pulls the core inlet down to **329 K by 600 s**; the R-Z outlet stays at
~993 K because the side reflector (~635 K, falling ~0.6 K/min) gives the
riser gas ~1 MW. The fission power overshoots to 4.13 MW at 120 s (the
empty delayed bank refilling) and holds 3.37 MW at 600 s.

### Prediction revised after the merge, before the reruns (2026-12-01)

Only what the drained blowdown moves; every other row of A and B stands.

| # | Revised prediction | Magnitude | Probability |
|---|---|---|---|
| A8/B8 | pressure | 3.0 MPa -> ~0.16 MPa at +120 s, 0.1013 MPa held after (`55c86e975`); the R-Z helium is then on the 1-bar extension (accepted) for the whole post-blowdown period, 1.3 % above its 1-bar floor | 95 % |
| A9 | bed natural-circulation upflow after the blowdown | falls roughly with the density squared, ~(0.1/0.9)^2 of the pre-merge 0.003-0.015 kg/s: **1e-5 to 5e-4 kg/s** | 60 % |
| A4/A5/A6, B3/B5/B6 | temperatures | within a few K of the pre-merge run over the hour: the in-vessel circulation carried little heat at 0.9 MPa, so losing most of it moves the centre and hot spot by at most ~5-10 K (centre slightly hotter, top slightly cooler) | 60 % |
| R | the R-Z solve accepts the boundary throughout | no helium-range refusal (0.1013 MPa = 1.013 bar) | 90 % |

### Results on the corrected opening, after the merge (2026-12-01)

Both runs on `9d47d9955` (stage 6 + `origin/develop`), `--headless 42000
600` on the default R-Z tier, watched live through the trend log (every
10 s through the trip, then every 1-5 min). **Neither was stopped:** no row
ran against its heat balance, no solver refused its boundary. The pre-trip
state at 600 s: fission 3.375 MW, decay 0.221 MW, hottest fuel zone
1268.45 K, centre 1051.20 K, bed mean 926.74 K, core inlet 328.7 K (the
steam generator pulled it down from 523 K, see the pre-merge note), outlet
992.5 K, RCCS + heads 145.0 kW, 2.991 MPa (rupture under way).

**Whole-plant ledger over the 4200 s:** scrammed **-2.65e-3 J of a
2.237 GJ source (-1.2e-12)**; ATWS **+2.90e-2 J of 2.581 GJ (+1.1e-11)**.

**A. Design-basis DLOFC, scram 7.06 s after the rupture.**

| t after rupture | fission MW | decay MW | RCCS + heads MW | hottest zone K | centre K | bed mean K | outlet K | pressure MPa |
|---|---|---|---|---|---|---|---|---|
| -10 s | 3.374 | 0.221 | 0.1450 | 1268.38 | 1051.16 | 926.74 | 992.5 | 3.000 |
| +10 s | 0.334 | 0.1995 | 0.1450 | 1270.89 | 1055.51 | 929.64 | 892.5 | 2.188 |
| +30 s | 0.091 | 0.142 | 0.1449 | 1268.68 | 1054.79 | 929.75 | 902.3 | 1.192 |
| +1 min | 0.039 | 0.120 | 0.1448 | 1267.15 | 1054.25 | 929.52 | 911.0 | 0.514 |
| +2 min | 0.010 | 0.102 | 0.1447 | 1265.14 | 1053.31 | 928.76 | 909.2 | 0.161 |
| +5 min | 0.0006 | 0.083 | 0.1444 | 1261.80 | 1053.18 | 926.27 | 898.1 | 0.101 |
| +10 min | 0 | 0.0715 | 0.1439 | 1257.08 | 1054.13 | 922.48 | 882.1 | 0.101 |
| +20 min | 0 | 0.0603 | 0.1429 | 1248.35 | 1055.32 | 915.95 | 856.9 | 0.101 |
| +30 min | 0 | 0.0538 | 0.1420 | 1240.52 | 1055.92 | 910.18 | 837.2 | 0.101 |
| +40 min | 0 | 0.0494 | 0.1411 | 1233.34 | 1056.17 | 904.86 | 821.2 | 0.101 |
| +50 min | 0 | 0.0461 | 0.1402 | 1226.58 | 1056.20 | 899.88 | 807.6 | 0.101 |
| +1 h | 0 | 0.0436 | 0.1394 | 1220.10 | 1056.07 | 895.17 | 796.0 | 0.101 |

Hottest zone peak 1271.21 K (998.1 degC) at +8 s; decay below RCCS at
+28 s; bed natural-circulation upflow 0.026 kg/s at +10 s, 0.007 at +30 s,
**exactly 0 from ~+60 s** (below ~0.5 MPa the buoyant stream no longer
reverses any part of the 0.01 kg/s loop floor at mid-height).

| # | Predicted | Result | Verdict |
|---|---|---|---|
| A1 | fission below decay within 60 s | by +30 s | hit |
| A2 | decay 0.17-0.22 / 0.06-0.08 / 0.035-0.05 MW | 0.1995 / 0.0715 / 0.0436 | hit |
| A3 | decay below RCCS at +10 to +90 s | +28 s | hit |
| A4 | hottest zone +0-5 K to +10 s; -5 to -25 K at +2 min; -15 to -45 K at +10 min; -50 to -130 K at 1 h | +2.8 K at +8 s; **-3.3 K; -11.4 K; -48.4 K** | hit; **miss** (slower); **miss**; **miss** (just short) |
| A5 | centre heats +5 to +40 K from its post-trip minimum | **+2.9 K** (1053.18 at +5 min -> 1056.20 at +50 min, flat by 1 h) | **miss** |
| A6 | bed mean -40 to -100 K at 1 h | **-31.6 K** | **miss** (less cooling) |
| A7 | RCCS 120-160 kW, slowly falling | 145.0 -> 139.4 kW | hit |
| A8 (revised) | ~0.16 MPa at +120 s, 0.1013 held | 0.161 MPa at +120 s, 0.101 held from ~+5 min | hit |
| A9 (revised) | upflow 1e-5 to 5e-4 kg/s after the blowdown | **0** | **miss** |
| R | no helium-range refusal | none | hit |

**B. ATWS DLOFC (no scram).**

| t after rupture | fission MW | decay MW | RCCS + heads MW | hottest zone K | centre K | bed mean K | Doppler (power-weighted fuel) K | pressure MPa |
|---|---|---|---|---|---|---|---|---|
| -10 s | 3.374 | 0.221 | 0.1450 | 1268.38 | 1051.16 | 926.74 | 935.9 | 3.000 |
| +10 s | 2.988 | 0.217 | 0.1450 | 1272.07 | 1057.00 | 930.08 | - | 2.188 |
| +30 s | 1.970 | 0.194 | 0.1449 | 1278.45 | 1067.22 | 935.09 | - | 1.192 |
| +1 min | 1.115 | 0.162 | 0.1448 | 1282.36 | 1074.12 | 939.43 | - | 0.514 |
| +2 min | 0.451 | 0.126 | 0.1447 | 1283.12 | 1077.39 | 943.07 | - | 0.161 |
| +5 min | 0.058 | 0.089 | 0.1444 | 1279.95 | 1077.41 | 943.61 | - | 0.101 |
| +10 min | 0.0041 | 0.073 | 0.1439 | 1274.70 | 1078.16 | 939.83 | - | 0.101 |
| +20 min | 0.0001 | 0.061 | 0.1429 | 1264.82 | 1079.08 | 932.47 | - | 0.101 |
| +30 min | 0.0001 | 0.054 | 0.1420 | 1256.14 | 1079.37 | 926.02 | - | 0.101 |
| +40 min | 0.023 | 0.050 | 0.1411 | 1248.55 | 1079.66 | 920.31 | - | 0.101 |
| +50 min | 0.108 | 0.053 | 0.1402 | 1257.69 | 1101.05 | 930.35 | - | 0.101 |
| +1 h | 0.0198 | 0.0456 | 0.1394 | 1251.78 | 1102.99 | 926.84 | - | 0.101 |

The power-weighted fuel (the kinetics' Doppler node) peaks at 953.63 K at
+105 s (+17.7 K); the hottest zone peaks at 1283.28 K (1010.1 degC) at
+97 s; fission falls below 10 % of the pre-trip power at +143 s.
**Re-criticality:** fission is back above 10 kW at **+39 min**, peaks at
**0.471 MW (14 % of pre-trip) at +44.5 min**, heats the core (centre
+21 K, bed mean +10 K in ~10 min) and falls back to 20 kW by 1 h, below
the RCCS duty again. With xenon off on every tier, nothing holds the core
down once the RCCS has cooled it below the temperatures that cancel the
rods.

| # | Predicted | Result | Verdict |
|---|---|---|---|
| B1 | power-weighted fuel +10 to +40 K by +2 min | +17.7 K at +105 s | hit |
| B2 | fission below 10 % by +2 to +5 min | +143 s | hit |
| B3 | hottest zone +0 to +30 K at +2 min, then falls; -20 to -100 K at 1 h | +14.7 K at +2 min (peak +14.8 K at +97 s); **-16.7 K at 1 h** | hit; **miss** (just short; the re-criticality reheated it) |
| B4 | fission 0.02-0.15 MW at 1 h; fission + decay within 50 % of RCCS | 0.0198 MW; (0.0654 MW) = 47 % of 0.1394 MW | **miss** on both, at the edges: the re-criticality came as one burst at +44.5 min, not a steady balance |
| B5 | bed mean within +-40 K at 1 h | +0.1 K | hit |
| B6 | centre heats +10 to +80 K | +51.8 K from its minimum (1051.2 -> 1103.0 K) | hit |
| B7 | RCCS 120-170 kW | 145.0 -> 139.4 kW | hit |
| B8 (revised) | as A8 | as A8 | hit |
| B9 | no power above the pre-trip power by more than 5 % | none; re-criticality peak 14 % of it | hit |

**Reading it.** Against the pre-merge runs (same opening, blowdown to
0.87 MPa), the drained primary removes the in-vessel natural circulation,
and that was not the small term I predicted: in the scrammed run the
centre fuel now **stays flat** (+2.9 K over the hour against +39 K with
circulation at 0.9 MPa), and the hot spot and bed mean cool slightly
less. The circulation had been carrying the hot bottom's heat up through
the core's centre. With it gone the core is conduction- and
radiation-cooled, which is the textbook depressurised case. The ATWS
shows the self-shutdown the plant is built to demonstrate (fission below
10 % in 2.4 min, no excursion) and, without xenon, a single re-criticality
burst at +44 min. **Nothing here is a validation**: one mesh, one step,
the plant not steady at the trip (core inlet 329 K, not 523 K), and no
published DLOFC of this opening to compare with.
