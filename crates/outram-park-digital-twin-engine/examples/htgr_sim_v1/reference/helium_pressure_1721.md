# The primary helium pressure as a state, and the DN65 break (gh:#1721)

> Research, education and V&V only. Not for licensing, operation or
> safety decisions. AI draft, unreviewed. **`htgr_sim_v1` is not in
> validation** (engine `AGENTS.md`): everything here is a first
> measurement of a new model, not a validation, and no published number is
> a target. Nothing was tuned to any of them.

The model is `physics/primary_helium.rs` (its module doc carries the CV
map, the equations and the stated omissions). This record holds the
prediction written **before** the live headless runs, then what the runs
showed.

## 1. The CV map and the opening inventory

| CV | Volume, m^3 | Source | Energy in the pressure step |
|---|---|---|---|
| bed void | 1.955 | TECDOC-1694 core volume 5.013 m^3 x void 0.39 | held by the pebbles |
| hot duct | 1.033 | hot plenum 0.75 **invented** + 0.0707 published duct in reflector + 3.0 m **invented** run of the published 300 mm bore | adiabatic |
| SG shell | 1.25 | **invented** (illustrative SG geometry) | held by the tube metal |
| cold duct | 1.697 | published 300/900 mm bores x the **invented** 3.0 m run | adiabatic |
| RPV annuli (hub, the break's CV) | 72.14 | **the remainder that makes 210 kg** at 3.0 MPa and 250/700 degC (gh:#403) | adiabatic |

**SUPERSEDED 2026-12-03 by section 5** (sourced volumes; the RPV annuli are
now 62.67 m^3 and the opening inventory 184.40 kg). Kept as the record.

Opening inventory: ~~**210.00 kg**~~ at 3.0 MPa on the one-node tier, by
construction (the RPV-annuli volume was sized from Yao et al.'s 210 kg), so
it is **not** an independent comparison. The independent one, from
TECDOC-1694's own in-RPV gas regions (`tecdoc_1694_in_rpv_helium_volumes`,
the R-Z region map, Fig 2.5 extents Uncertain, graphite open porosity not
counted), measured 2026-12-03:

| | TECDOC-1694 | model |
|---|---|---|
| bed void (incl. discharge tube) | 2.170 m^3 | 1.955 m^3 |
| hot plenum + bottom-reflector borings | 0.986 m^3 | 0.75 m^3 (invented) |
| in-RPV cold helium | 62.47 m^3 | 72.14 m^3 (RPV annuli, which also lumps the unsourced SG vessel, circulator and connection tubes) |
| implied inventory (TECDOC in-RPV + the model's ex-vessel CVs, 3.0 MPa, design temperatures) | **184.3 kg, -12.3 % on 210 kg** | 210 kg |

The 25.7 kg gap is what the unsourced ex-vessel volumes (the SG pressure
vessel's free volume, 2.6 m ID and > 11 m high, [S2] s.3; the circulator;
the six connection tubes) would have to hold: ~9.7 m^3 of 250 degC helium.
That is plausible, not checked. Replacing the remainder by a sourced
in-RPV volume plus a sourced SG-vessel volume needs the maintainer (it
moves the RPV-annuli CV's volume and so every transit time).

## 2. The break, and the isolated pressure step (unit level)

- DN65 (65 mm, `C_d = 1`, the ideal nozzle; no source gives `C_d`) from
  3.0 MPa, 250 degC: **6.905 kg/s choked, +4.9 %** on Gao & Shi's
  6.58 kg/s (s.5.3.1). The 62 mm [S2] reading would give ~6.3 kg/s.
- The ideal-gas orifice on the real stagnation state agrees with a
  real-gas isentropic nozzle (CoolProp `state_ps`) to -0.21 %.
- Isolated pressure step, design states held, 0.1 s steps: per step the
  mass closes to 1e-12 and the energy to 1e-9; the cold duct, which only
  loses mass, ends at 134.78 K against the ideal isentrope's 134.92 K.
  ~~From 210.00 kg: 0.2 MPa at 67.4 s, 0.1013 MPa at 120 s, 185.41 kg out by
  300 s; hub 149.2 K.~~ Since section 5: from 184.40 kg, 0.2 MPa at 59.5 s,
  0.1013 MPa at 120 s, 163.21 kg out by 300 s; hub 151.8 K, cold duct
  134.76 K.

## 3. Prediction for the live plant runs, written before them (2026-12-03)

**Normal steady run** (`--headless`, default R-Z tier, no scenario):

- pressure stays within about 1 % of 3.0 MPa and moves only as the loop's
  mean helium temperature moves (fixed inventory, no inventory control);
- `primary_helium_kg` constant to round-off; `break_flow_kg_s` NAN;
- every other trend as before the change to within the pressure's effect
  (bed friction and circulator work through the density): no visible change.

**DLOFC with scram at 600 s** (`--dlofc-scram-at 600`, R-Z tier):

| Quantity | Predicted | Why |
|---|---|---|
| initial break flow | 6.9 kg/s, choked | section 2 |
| time to 0.2 MPa after the break | 65-70 s | the isolated step gave 67.4 s; the plant adds the thermal steps, small over a minute |
| pressure at +120 s | ~0.101-0.105 MPa | subsonic tail onto the cavity |
| discharged by +120 s | ~183-186 kg | isentropic blowdown leaves ~25 kg of cold gas in 72 m^3 |
| Gao & Shi | "within 2 min", ~150 kg | so: drained within 2 min **agrees**; the mass **+22 to +24 %** over 150 kg |
| prescribed curve (the ablation) | 0.2 MPa at 104 s, 199 kg by 120 s, 202.9 kg total | the modelled break drains faster early and leaves more gas (cold) |
| core inlet (RPV annuli) temperature | falls from ~523 K to ~150 K within 2 min, then stays cold | adiabatic CV, no wall heat transfer (stated omission); the R-Z gas properties clamp at 293 K |
| afterwards | pressure at the cavity; inventory slowly falls as the bed void gas heats | no backflow |
| energy ledger residual | <= 1e-9 per step | break enthalpy and expansion work booked |

**Fishy, stop the run if:** pressure below the cavity (R-Z helium fits end
at 1 bar); inventory moving in the normal run; a CV heating with no
source; the ledger residual growing; the core heating faster than the
pre-change DLOFC rows (the gas carries < 1 % of the core's heat).

## 4. What the runs showed (2026-12-03, branch `claude/helium-pressure-1721`)

Both runs were watched live through the trend log (`OUTRAM_TREND_LOG`),
columns `primary_pressure_mpa`, `primary_helium_kg`, `break_flow_kg_s`
added for this.

### Stop 1: the "normal steady run" prediction missed, the cause is not new

`htgr_sim_v1 --headless 12000 100 --dlofc-scram-at 600` (R-Z tier). The
first 600 s are a normal run. Prediction: pressure within ~1 % of 3.0 MPa.
**Observed: it fell from 3.000 to 1.840 MPa by 600 s**, while the
inventory held at 209.87 kg to the last printed digit:

| t, s | fission, MW | SG duty, MW | core inlet, K | pressure, MPa | inventory, kg |
|---|---|---|---|---|---|
| 0.1 | 2.17 | 11.57 | 523.1 | 3.000 | 209.8717 |
| 19.1 | 0.13 | 13.74 | 498.9 | 2.839 | 209.8717 |
| 79.1 | 7.29 | 7.04 | 422.9 | 2.420 | 209.8717 |
| 598 | 3.39 | -- | 317.0 | 1.840 | 209.8717 |

Cause, found before going on: the R-Z plant opens with the **core** steady
and the steam generator and secondary as the one-node plant builds them
(`HtgrPlant::new_rz_porous_at_power`); the steam generator then takes
11-18 MW from a loop the core feeds with ~3 MW and pulls the core inlet
from 523 K to 317 K. That cooling is **recorded before this change**
(`rz_tier_dlofc.md`: "pulls the core inlet down to 329 K by 600 s"). A
sealed inventory in a cooling loop loses pressure: `p ~ M / sum(V/T)`, and
93 % of the gas is in the RPV annuli at the core-inlet temperature
(523 -> 317 K would give 1.82 MPa alone). So the physics of this change
is right and the prediction ignored a known unsteady opening. Not fixed
here (the opening is gh:#2033's); stated. The real plant would also hold
its pressure with its helium inventory control system, which this model
does not have (module doc).

The one-node plant (`--tier one-node`) shows the same in smaller form:
2.68 MPa at 60 s (core inlet 523 -> 470 K).

### The DLOFC on the R-Z tier (break at 600 s, from 1.832 MPa)

| t after break, s | break flow, kg/s | pressure, MPa | out, kg | core inlet, K |
|---|---|---|---|---|
| 0 (first step) | 5.416 | 1.8321 | 0.54 | 316.5 |
| 10 | 3.918 | 1.2281 | 46.6 | 272.3 |
| 30 | 2.211 | 0.6092 | 105.7 | 210.9 |
| 60 | 1.060 | 0.2490 | 152.1 | 153.7 |
| 70 | 0.850 | 0.1918 | 161.6 | 141.1 |
| 100 | 0.264 | 0.1091 | 178.1 | 120.9 |
| 120 | 0.068 | 0.1019 | 180.8 | 123.2 |
| 500 | 0.024 | 0.1015 | 196.2 | 265.5 |

Ledger: the cumulative residual of the trace was 1.1e-2 J after 1200 s.

### The DLOFC on the one-node tier (break at 60 s, from 2.682 MPa)

`htgr_sim_v1 --headless 4800 100 --tier one-node --dlofc-scram-at 60`:

| t after break, s | break flow, kg/s | pressure, MPa | out, kg | core inlet, K |
|---|---|---|---|---|
| 0 (first step) | 6.505 | 2.6825 | 0.65 | 470.3 |
| 10 | 4.420 | 1.6611 | 54.4 | 391.5 |
| 30 | 2.260 | 0.7275 | 117.9 | 288.1 |
| 60 | 0.981 | 0.2636 | 163.1 | 201.2 |
| 70 | 0.769 | 0.1978 | 171.8 | 184.0 |
| 100 | 0.229 | 0.1092 | 186.4 | 162.7 |
| 120 | 0.090 | 0.1026 | 189.1 | 172.7 |
| 324 | -- | 0.1016 | 200.1 (9.9 kg left) | 366.2 |

### Against the prediction, Gao & Shi and the prescribed curve

| | predicted (from 3.0 MPa) | R-Z (from 1.83 MPa) | one-node (from 2.68 MPa) | Gao & Shi | prescribed (ablation) |
|---|---|---|---|---|---|
| first break flow | 6.9 kg/s choked | 5.42 choked | 6.51 choked | 6.58 kg/s | 6.58 kg/s (input) |
| to 0.2 MPa | 65-70 s | ~~about 69 s~~ ~60 s (s.5.4) | ~~about 69 s~~ ~61 s (s.5.4) | -- | ~100-104 s |
| pressure at +2 min | 0.101-0.105 MPa | 0.1019 | 0.1026 | "drained within 2 min" | ~0.11-0.12 |
| out by +2 min | 183-186 kg | ~~180.8 kg~~ 160.2 kg (s.5.4) | ~~189.1 kg~~ 167.5 kg (s.5.4) | ~150 kg | ~198-199 kg |

- **"Drained within 2 min": agrees** on both tiers (at the cavity pressure to
  within 1 kPa at +2 min), uncalibrated.
- ~~**The mass: +21 % (R-Z) and +26 % (one-node) over Gao & Shi's ~150 kg.**~~
  **Superseded by s.5.4: +6.8 % (R-Z) and +11.7 % (one-node)** once the
  inventory came from sourced volumes. The original text:
  Smaller than the prescribed curve's +35 % because the adiabatic gas left in
  the vessel is cold and so dense (~25 kg at the cavity pressure, instead of
  ~7 kg at 523 K). The +21-26 % is the disagreement, recorded, not fitted:
  the 210 kg inventory is the larger input (section 1: TECDOC-1694's in-RPV
  gas implies 184 kg plus the unsourced ex-vessel volumes).
- **Faster than the prescribed curve early** (0.2 MPa at ~69 s against
  ~100 s): choked flow falls as `p^(5/6)` in an isentropic blowdown
  (`rho c ~ p^(1/g) p^((g-1)/(2g))`), not as `p` (the ablation's exponential).
- **Core inlet (RPV annuli) gas: 523/470 K -> 121-163 K in the blowdown,
  then warming** by the 0.01 kg/s trip-floor circulation from the hot side
  (to 266 K at +500 s on R-Z, 366 K at +324 s on one-node), which pushes out
  more gas (0.02-0.05 kg/s): as predicted, the adiabatic CVs have no wall
  heat transfer (the cold dip is the bound of that omission).
- **Fuel:** the R-Z core's fuel and bed trends show no visible effect of
  the depressurisation (peak fuel 997 degC at 122 s, before the break; bed
  926.8 -> 929.5 K over the first 10 s after the break, then cooling), as
  predicted (the gas carries < 1 % of the core's heat once the circulator
  stops).

**What moved:** the DLOFC discharge (`dlofc_discharged_kg`) and the primary
pressure on every DLOFC trend row, and the primary pressure in normal
operation (now following the loop temperature). Nothing in the validation
hold was re-measured.

### The plant-level tests (2026-12-03)

- `a_modelled_dlofc_conserves_energy_and_helium_mass_and_drains_to_the_cavity`
  (one-node, 30 s at the design commands, then DLOFC with scram for 150 s):
  first break flow ~~**7.046 kg/s**~~ **7.052 kg/s** choked (the pressure had risen to ~3.04 MPa
  in the first 30 s), 0.2 MPa at ~~**69.2 s**~~ **61.0 s**, ~~0.10218~~ 0.10206 MPa at 150 s,
  ~~**193.18 kg** out of 210.00 kg~~ **171.06 kg out of 184.40 kg** (s.5.4); worst step ledger residual ~~**2.0e-10**~~ **2.2e-10** of
  the step's gross; helium mass ledger ~~**-2.9e-13 kg**~~ **-1.4e-13 kg** (s.5.4).
- `an_illustrative_small_break_depressurises_more_slowly` (A_DN65/10,
  **illustrative, not an SB-LOCA definition**, gh:#1716 child 3): ~~0.708~~ 0.709 kg/s
  choked, ~~2.337 MPa and 37.6 kg~~ 2.254 MPa and 37.1 kg out at 60 s; ledger 4.9e-11 (s.5.4).
- `the_primary_pressure_state_is_on_by_default`: opening inventory
  ~~210.0000 kg; 3.0444 MPa~~ 184.4013 kg; 3.0527 MPa after 2 s at the design commands (the one-node
  loop heats at opening; sealed inventory).
- Routed to the held-pressure ablation they describe (their pinned numbers
  are the prescribed curve's, unchanged): `dlofc_atws_conserves_energy_and_vents_the_published_mass`,
  `the_design_basis_dlofc_scrams_and_leaves_the_decay_heat_to_the_passive_path`.
- The ignored fixture test `matches_the_recorded_reference_baseline` is
  stale (new trace column, pressure in normal operation); not regenerated
  (validation hold).


## 5. Sourced volumes replace the 210 kg remainder (maintainer decision, 2026-12-03)

Maintainer, on gh:#1721, 2026-12-03: "Yes" to replacing the RPV-annuli
remainder with sourced volumes. Nothing below is sized from 210 kg.

### 5.1 The new CV map

| CV | Volume, m^3 | Source |
|---|---|---|
| bed void | 1.955 (unchanged) | Tab 2.3 core volume 5.013 m^3 x Tab 2.5 void 0.39 (`one_node::bed_void_volume`) |
| hot duct | ~~1.033~~ **1.269** | **TECDOC-1694** hot plenum + small plenum + bottom-reflector borings **0.986** (R-Z map; ~~0.75 invented~~) + 0.0707 published in-reflector duct ([S3] Tab VI) + 3.0 m **ASSUMED** run of the published 300 mm bore |
| SG shell | 1.25 (unchanged) | **ASSUMED** (`SteamGeneratorGeometry::htr10_illustrative`) |
| cold duct | 1.697 (unchanged) | published 300/900 mm bores x the **ASSUMED** 3.0 m run |
| RPV annuli (hub) | ~~72.14~~ **62.67** | **TECDOC-1694** in-RPV cold side **62.47** + discharge tube **0.204** (assumed cold side), R-Z map (`primary_loop::rpv_annuli_volume`) |
| total | ~~78.07~~ **68.84** | |

The R-Z map is `outram_foam_appbuilder_lib::htr10_rz` (Tab 2.4 regions on
the Fig 2.5 mesh lines, extents Uncertain; Tab 2.5 void fractions; helium
cavities at 1), grouped by `primary_helium::tecdoc_1694_in_rpv_helium`.
Independent cross-check of the map: its riser ring holds **0.5126 m^3**
against the published 20 boreholes' 0.5077 m^3 ([S3] Table VI), **+0.96 %**.

**The bed void, reconciled.** TECDOC-1694's 2.170 m^3 (section 1) is the
core and cone **1.966 m^3** plus the discharge tube **0.204 m^3**. The bed
CV keeps **1.955 m^3**: the core and cone describe the same bed, and 1.955
(Tab 2.3's 5.013 m^3 x 0.39) is the volume the bed's own thermal node
holds; the map's 1.966 is +0.6 % from its stepped cone. The discharge tube
is not bed in the thermal model, so its gas goes to the RPV annuli,
**assumed cold**: [S2] s.5 (plant-data sheet s.4.4 step 5) feeds the tube
from the cold helium at the bottom of the vessel, and how far the
discharged pebbles heat that bypass gas is not resolved. At the hot-side
density it would hold 0.26 kg less.

### 5.2 Sources searched for the SG vessel and the hot gas duct: none found

Searched 2026-12-03 for the SG pressure vessel's helium volume, the
circulator casing, the six connection tubes and the length of the
cross-vessel hot gas duct: `reference/References.md`; the plant-data sheet
`docs/reactor-scoping/htr10-plant-data.md` s.4-5 (its [S1]-[S5]: Wu, Lin and
Zhong 2002, Qin 1996 JAERI-Conf, Sunny and Ilas 2010, McDowell et al. 2011,
Gao & Shi 2002); `docs/reactor-scoping/htr10-th-benchmark.md` (TECDOC-1694:
the R-Z map ends at the RPV, its outer regions are boundary conditions);
the `kovan-literature/derived/` notes on TECDOC-1382 and Gao & Shi; the
`reactor-literature` open corpus (162 files; the one HTR-10 paper, Putra et
al. 2021, is core physics only). **No open source gives any of them.** The
nearest is [S2] s.3: the SG pressure vessel is 2.6 m in diameter and "more
than 11 m" high (an Uncertain scan reading), an envelope of ~58 m^3 gross,
not a free volume. So:

- the SG shell side keeps its 1.25 m^3, **ASSUMED**;
- the hot gas duct keeps its 3.0 m run, **ASSUMED** (its bore is published);
- the SG vessel/sleeve annulus, the circulator casing and the connection
  tubes, which the old remainder lumped in, are **not carried**: no volume
  for them is invented, and none is sized to reach 210 kg. The inventory is
  therefore low on that side by whatever they hold.

### 5.3 Prediction, written before the reruns (2026-12-03)

Volumes are inputs; their sum and the design-point inventory were computed
by the unit tests before this prediction (`the_cv_volumes_are_sourced_...`,
`the_tecdoc_1694_in_rpv_volume_is_compared_with_the_cv_map`): **184.40 kg**
at 3.0 MPa and the design temperatures, **-12.2 %** on 210 kg (section 1's
estimate, 184.3 kg, used the map's 2.17 m^3 bed and 0.75 plenum mix; this
is the CV map itself). The hub still holds 93.1 % of it.

Reasoning: the break flow depends on the hub's pressure and temperature,
not on its volume; the blowdown's time scale is `V / (A c)`, so the hub
dominated volume ratio 68.84 / 78.07 = **0.882** shortens it; the mass out
scales with the inventory, 184.4 / 210 = **0.878**; the normal-run pressure
is `p ~ M / sum(V/T)`, both scaled by about the same factor, so it does not
move.

| Quantity | Before (sections 2, 4) | Predicted now |
|---|---|---|
| opening inventory, one-node | 210.00 kg | **184.4 kg** |
| opening inventory, R-Z | 209.87 kg | **~184.3 kg** |
| DN65 initial flow from 3.0 MPa, 523 K (unit) | 6.905 kg/s | **6.905 kg/s, unchanged** |
| first break flow, R-Z run / one-node run | 5.42 / 6.51 kg/s | **unchanged to ~1 %** (same opening transient, same hub state) |
| normal-run pressure, R-Z at 600 s / one-node at 60 s | 1.840 / 2.68 MPa | **unchanged to ~1 %** |
| isolated step: to 0.2 MPa / out by 300 s | 67.4 s / 185.41 kg | **~59 s / ~163 kg** |
| live runs: to 0.2 MPa after the break | ~69 s | **~61 s** (both tiers) |
| live runs: pressure at +2 min | 0.1019 / 0.1026 MPa | **~0.1015-0.102 MPa** (closer to the cavity) |
| live runs: out by +2 min, R-Z / one-node | 180.8 / 189.1 kg | **~159 / ~166 kg** |
| against Gao & Shi's ~150 kg | +21 / +26 % | **~+6 / ~+11 %** |
| "drained within 2 min" | agrees | **agrees, by a wider margin** |
| plant test: to 0.2 MPa / out by 150 s | 69.2 s / 193.18 kg of 210.00 | **~61 s / ~170 kg of ~184.5** |
| transit times | RPV annuli 45.97 s, whole loop 48.84 s, hot duct 0.355 s | **shorter** in the RPV annuli and whole loop (less mass), **longer** in the hot duct (more volume); measured by the unit test before this table: 39.94 s, 42.88 s, 0.436 s |
| energy ledger / helium mass ledger | <= 1e-9 / ~1e-13 kg | **unchanged** (the volumes do not enter the closure) |

**Fishy, stop the run if:** the opening inventory is not ~184 kg; the
normal-run pressure moves more than ~2 % from the previous rows; the
blowdown is slower than before; the ledger residual grows.

**What must not move:** the source term's cycle time ~~and the water-ingress
mixture~~ still reads Yao's 210 kg (`htr10_primary_helium_inventory_kg`,
unchanged, its doc corrected); ~~the held-pressure ablation keeps 210 kg.~~
**CHANGED 2026-12-03, s.6:** the water ingress and the held-pressure
ablation now start from the loop's own helium. Any
existing V&V pin that moves is listed and stopped on, not re-measured.

### 5.4 What the reruns showed (2026-12-03)

Same commands as section 4, binary built from `e5ae451a1`, both watched
live through `OUTRAM_TREND_LOG`. Neither was stopped: no row crossed the
"fishy" list in s.5.3.

**Normal run, R-Z (first 600 s of `--headless 12000 100 --dlofc-scram-at 600`).**
Inventory **184.2649 kg**, constant to the last printed digit (predicted
~184.3).

| t, s | before: core inlet, K | before: pressure, MPa | now: core inlet, K | now: pressure, MPa |
|---|---|---|---|---|
| 19.1 | 498.9 | 2.839 | 495.9 | 2.820 (-0.7 %) |
| 79.1 | 422.9 | 2.420 | 414.0 | 2.373 (-1.9 %) |
| 598 | 317.0 | 1.840 | 316.7 | 1.842 (+0.1 %) |

The end state is unchanged, as predicted. The early rows fall faster, up
to -1.9 % at 79 s. That is inside the ~2 % stop line but outside the ~1 %
predicted. The cause: the RPV annuli now hold 171.7 kg instead of 197.7 kg,
so their transit time is 39.9 s instead of 46.0 s, and the steam generator's
over-cooling at opening reaches the core inlet sooner. The size was not
predicted; the direction is what the smaller mass implies.

**One-node normal run (first 60 s):** 2.658 MPa at 60 s (before 2.68,
-0.9 %); inventory 184.4013 kg constant.

**DLOFC, R-Z (break at 600 s, from 1.834 MPa):**

| t after break, s | break flow, kg/s | pressure, MPa | out, kg | core inlet, K |
|---|---|---|---|---|
| 0 (first step) | 5.424 | 1.8338 | 0.54 | 316.1 |
| 10 | 3.763 | 1.1690 | 45.7 | 267.6 |
| 30 | 1.986 | 0.5356 | 100.7 | 202.3 |
| 60 | 0.884 | 0.2016 | 140.9 | 144.8 |
| 70 | 0.658 | 0.1533 | 148.6 | 133.1 |
| 100 | 0.091 | 0.1023 | 158.8 | 123.3 |
| 120 | 0.061 | 0.1018 | 160.2 | 129.5 |
| 500 | 0.019 | 0.1014 | 173.9 | 305.6 |

Peak fuel 997.28 degC at 122 s, before the break (unchanged). Bed 926.75 ->
929.5 K over the first 10 s after the break, then cooling (unchanged).
The core-inlet gas warms faster after the dip (305.6 K at +500 s, before
265.5 K): there is less of it. Trace energy ledger: cumulative residual
**1.16e-2 J** after 1200 s (before 1.1e-2 J).

**DLOFC, one-node (break at 60 s, from 2.658 MPa):**

| t after break, s | break flow, kg/s | pressure, MPa | out, kg | core inlet, K |
|---|---|---|---|---|
| 0 (first step) | 6.476 | 2.6580 | 0.65 | 465.9 |
| 10 | 4.196 | 1.5539 | 52.9 | 380.2 |
| 30 | 1.995 | 0.6242 | 111.1 | 272.4 |
| 60 | 0.804 | 0.2088 | 149.7 | 187.8 |
| 70 | 0.588 | 0.1551 | 156.6 | 173.0 |
| 120 | 0.079 | 0.1024 | 167.5 | 186.0 |

Cumulative ledger residual 3.55e-3 J after 480 s.

**Prediction against result.**

| Quantity | Predicted | Measured |
|---|---|---|
| opening inventory, one-node / R-Z | 184.4 / ~184.3 kg | **184.40 / 184.26 kg** |
| DN65 from 3.0 MPa, 523 K | 6.905 kg/s | **6.905 kg/s** |
| first break flow, R-Z / one-node | unchanged to ~1 % (5.42 / 6.51) | **5.424 / 6.476 kg/s** (+0.1 / -0.5 %) |
| normal-run pressure, R-Z 600 s / one-node 60 s | unchanged to ~1 % | **1.842 / 2.658 MPa** (+0.1 / -0.9 %); early R-Z rows up to -1.9 % (above) |
| isolated step: to 0.2 MPa / out by 300 s | ~59 s / ~163 kg | **59.5 s / 163.21 kg** |
| live: to 0.2 MPa after the break | ~61 s | **~60 s (R-Z), ~61 s (one-node)** |
| live: pressure at +2 min | 0.1015-0.102 MPa | **0.1018 / 0.1024 MPa** |
| live: out by +2 min, R-Z / one-node | ~159 / ~166 kg | **160.2 / 167.5 kg** |
| plant test: to 0.2 MPa / out by 150 s | ~61 s / ~170 kg | **61.0 s / 171.06 kg of 184.40** |
| transit times | shorter RPV annuli and loop, longer hot duct | **39.94 s, 42.88 s, 0.436 s** |
| ledgers | unchanged | worst step 2.2e-10 of gross (plant test); helium mass -1.4e-13 kg |

**The comparisons, now real ones (uncalibrated; nothing tuned):**

- **Inventory: 184.40 kg against Yao's ~210 kg, -12.2 %.** The model's
  volumes no longer know the 210 kg. The missing gas is in volumes no open
  source dimensions (s.5.2): 25.6 kg would need ~9.3 m^3 of 250 degC
  helium, well inside the SG vessel's ~58 m^3 envelope. So the gap is
  plausible, but not checked.
- **Blowdown, "drained within 2 min" (Gao & Shi s.5.3.1): agrees** on both
  tiers, by a wider margin than before (0.2 MPa at ~60 s; within 2.4 kPa of
  the cavity at +2 min).
- **Mass out, ~150 kg (Gao & Shi): +6.8 % (R-Z, 160.2 kg) and +11.7 %
  (one-node, 167.5 kg)** by +2 min, against ~~+21 / +26 %~~ before. The
  disagreement shrank because the inventory input changed, not because
  anything was fitted to it.
- **Initial break flow, 6.58 kg/s: 6.905 kg/s from 3.0 MPa, +4.9 %**,
  unchanged (it does not depend on the volumes).

**What moved:** the opening inventory (210 -> 184.4 kg), every DLOFC
discharge and time to depressurise, the RPV-annuli, whole-loop and hot-duct
transit times, and the early normal-run pressure on R-Z. **What did not:**
the peak fuel temperature; the source term's cycle time, ~~the water-ingress
mixture's opening helium and the held-pressure ablation,~~ which still reads
Yao's 210 kg (`htr10_primary_helium_inventory_kg`). ~~Whether those three
should read the loop's inventory is for the maintainer.~~ **Decided
2026-12-03 (s.6):** the cycle time keeps 210 kg; the water ingress and the
held-pressure ablation read the loop's own helium.

**A pin moved and was not regenerated:**
`control_volumes::tests::the_control_volume_list_matches_the_pinned_fixture`
fails, as it should. `reference/control_volumes_structure.csv` pins the CV
volumes, and exactly two changed: `primary.hot_duct` 1.032744 -> 1.268656
m^3 and `primary.rpv_annuli` 72.14181 -> 62.67185 m^3. Every id, role and
neighbour is unchanged (checked with `--dump-cvs`). The fixture is left for
the maintainer to regenerate (`--dump-cvs`, first eight columns).

## 6. Which inventory each consumer reads (maintainer direction, 2026-12-03)

Maintainer, on gh:#1721, 2026-12-03: "Move the numbers if the physics and
modelling is more correct". Three consumers still read Yao's 210 kg through
`fission_product_release::htr10_primary_helium_inventory_kg`. Each is judged
on its own; nothing below is chosen by which way a comparison moves.

### 6.1 The decisions

| Consumer | Reads now | Decision | Why |
|---|---|---|---|
| (a) source term's cycle time `M / m_dot` (`htr10_pool_rates`) | 210 kg | **keep 210 kg** | Liu & Cao's deposition is **per cycle of the whole plant's circuit**, and the gas the model lacks (SG pressure-vessel free volume, circulator, connecting tubes, s.5.2) is in that circuit's flow path, so the plant's cycle time is the plant's inventory over the flow; the modelled 184.4 kg is known short of exactly that gas. The same pool's clean-up constant is Yao's 5 %/h **of the same 210 kg** (10.5 kg/h / 210 kg); reading 184.4 kg in the plate-out term alone would mix two inventories in one pool model. Its numbers are also Liu & Cao Table 3/8 comparisons under the validation hold. |
| (b) water ingress's opening helium (`WaterIngress::start`) | 210 kg at the design 3.0 MPa | **switch to the live helium state**: the loop's inventory **and** its pressure at the rupture (on the held-pressure ablation, that ablation's CV mass at 3.0 MPa) | The water-ingress pressure is `p0 (n / n_He0) (sum V/T)_0 / (sum V/T)`, so its reference `(p0, n_He0, sum V/T)` must be one ideal-gas state of the gas the steam mixes into. The `sum V/T` is the modelled CVs' (184.4 kg at 3.0 MPa); with `n_He0` from 210 kg, every mole of steam raised the pressure by only 184.4/210 = 0.878 of what the ideal gas in those volumes gives. And the relief already takes `vented_fraction x` **the live inventory** off the helium mass ledger (`HtgrPlant::step`), while the mixture's own helium started from 210 kg: two helium inventories for one gas. The pressure reference was the design 3.0 MPa even when the live state was elsewhere (R-Z opens cooling, 1.84 MPa by 600 s, s.4). |
| (c) held-pressure DLOFC ablation (`Depressurisation::start` on `without_primary_pressure_state`) | 210 kg | **switch to the ablation's own CV mass** at the rupture, the CVs' 3.0 MPa masses at their current temperatures (`PrimaryHelium::open` at the design pressure) | An ablation removes **one** term. The held-pressure ablation is defined as "CVs at 3.0 MPa, the prescribed exponential blowdown, the derived readout"; its CVs hold ~184.4 kg since s.5, so draining 210 kg from them is a mass the ablation's own loop never held, and a default-vs-ablation comparison would mix the pressure model with a 25.6 kg inventory difference. "Keep the old behaviour by design" no longer holds anyway: the old behaviour had CVs sized to hold 210 kg (s.5 removed that). The prescribed curve's published inputs (6.58 kg/s initial rate, drained to the cavity) are kept. |

### 6.2 Prediction, written before the change (2026-12-03)

Baseline measured on `a01516506` the same day (the four tests below,
`--nocapture`).

**(b) water ingress.** The steam's pressure rise scales as `p0 / n_He0`:
`n_He0` falls 210 -> 184.4 kg (x 1.139); `p0` is the live pressure at the
rupture instead of 3.0 MPa: ~3.04 MPa on the one-node plant after 30 s at
the design commands (s.4 plant test), ~2.9 MPa on R-Z after 10 s at its
opening commands (s.5.4, falling from 3.0). So the steam partial pressure
rises **~+15 %** (one-node) and **~+10 %** (R-Z).

| Quantity | Before (`a01516506`) | Predicted |
|---|---|---|
| one-node, 90 s: pressure (unvented arithmetic: 3.04 x (1 + 7268/46070) x 1.0128) | 3.4591 MPa, peak 3.4591, relief never opened | **would be ~3.56 MPa, so relief chain 1 opens at 3.5 MPa** ~44 s after the rupture; it vents ~0.11 %/s (85 L/s of ~78 m^3) and does not close (2.9 MPa); peak **~3.50-3.52 MPa**, end **~3.35-3.45 MPa** |
| one-node, 90 s: graphite gasified | 0.6855 kg | **up, +0 to +15 %** (BLH rate rises no faster than the steam partial pressure) |
| one-node: reaction heat | 7.4939e6 J | up with the gasified carbon, same ratio |
| one-node: steam held | 7153.6 mol | **down a little** (more consumed, and the relief vents steam) |
| R-Z, 60 s: reaction heat | 4.0995e1 J | **up ~+0 to +10 %** |
| ledgers (energy / helium mass) | <= 1e-9 / ~1e-13 kg | **unchanged** |
| Gao & Shi s.5.4 "3.5 MPa at ~3 h" (the 4 h V&V test, validation hold, not re-run) | relief opened at 357 s on 2026-09-29 | **earlier still**: the disagreement grows; recorded as stale, not re-measured |

**(c) held-pressure ablation.** Inventory at the rupture `m ~ 184.4 kg`
(the CVs' 3.0 MPa mass at the 30 s temperatures, within ~1 %); drainable
`m (1 - 0.101325/3.0)` = **~178.2 kg** (before 202.9); `tau` = 178.2 / 6.58
= **~27.1 s** (before 30.84 s).

| Quantity | Before (`a01516506`) | Predicted |
|---|---|---|
| ATWS ablation, 150 s: discharged | 201.34 kg | **~177.5 kg** |
| ATWS ablation, 150 s: pressure readout | 0.1239 MPa | **~0.113 MPa** (excess `exp(-5.54)` = 0.39 % of 2.9 MPa) |
| DBA ablation, 60 s: discharged | 173.91 kg | **~158.7 kg** |
| against Gao & Shi's ~150 kg (the drained total) | +35 % | **~+19 %** |
| ledgers | <= 1e-9 | **unchanged** |
| the modelled (default) DLOFC, every row of s.5.4 | -- | **unchanged** (it reads the live state already) |

**(a)** nothing moves.

**Fishy, stop if:** the opening helium of the water ingress is not the
live inventory to 1e-12; the one-node water-ingress pressure moves
**down**; the relief vents more than ~10 % in the 90 s test; the ablation's
drainable mass is outside 176-180 kg; any ledger residual grows past 1e-9.

### 6.3 What the change measured (2026-12-03)

Same four tests as the baseline, built from the change on top of
`75c772227`, `--nocapture`; then the held-pressure ablation live on both
tiers (`--headless 2400 100 --dlofc-scram-at 60 --held-pressure`, one-node
with `--tier one-node`), watched through `OUTRAM_TREND_LOG`. Water ingress
has no headless switch, so its plant tests are its live runs.

**(b) water ingress, one-node (30 s lead at the design commands, 90 s).**

| Quantity | Before | Predicted | Measured |
|---|---|---|---|
| opening helium / pressure | 210 kg / 3.0 MPa | the live state | **184.4013 kg / 3.1579 MPa**, equal to the live state (pinned, 1e-12) |
| pressure at 90 s | 3.4591 MPa | ~3.35-3.45 MPa | **3.3346 MPa** (just under the range) |
| peak pressure | 3.4591 MPa, relief never opened | ~3.50-3.52 MPa, chain 1 opens | **3.5833 MPa, chain 1 opens** (peak above the range) |
| relief vented, chains open at 90 s | 0, 0 | ~5 %, 1 | **6.40 %, 1** (inside the 10 % stop line) |
| graphite gasified | 0.6855 kg | +0 to +15 % | **0.6894 kg (+0.6 %)** |
| reaction heat | 7.4939e6 J | same ratio | **7.5360e6 J (+0.6 %)** |
| steam held | 7153.6 mol | down a little | **6709.4 mol (-6.2 %)** |
| worst step ledger residual | 1.93e-10 | <= 1e-9 | **1.71e-10** |

**The miss, and its cause:** the live pressure at the rupture was
**3.158 MPa, not the ~3.04 MPa assumed** (the 3.04 figure was read from the
s.4 plant test, which was before s.5's volumes; with them the sealed
one-node loop heats to 3.158 MPa in the first 30 s at the design commands).
The unvented arithmetic with 3.158 MPa is 3.158 x 1.1578 x 1.0128 = 3.70
MPa, so the ingress outruns chain 1's 85 L/s for a while: the peak lands at
3.58 MPa rather than at the 3.5 MPa set point, short of chain 2's 3.72 MPa.
The direction (up, relief opens) is as predicted; the sizes followed from
the wrong `p0`, not from a new effect.

**(b) water ingress, R-Z (10 s lead at the opening commands, 60 s).**
Opens on **184.2649 kg at 2.9010 MPa** (predicted ~2.9 MPa); after 60 s
3.0069 MPa, relief shut (the pressure was not printed before this change,
so there is no before value); reaction heat ~~4.0995e1~~ **4.2471e1 J
(+3.6 %**, predicted +0 to +10 %); worst step residual 4.49e-10.

**(c) held-pressure ablation, tests (30 s lead at the design commands).**

| Quantity | Before | Predicted | Measured |
|---|---|---|---|
| CV mass at the rupture (3.0 MPa) | 210 kg (Yao) | ~184.4 kg | **176.98 kg** |
| drainable / tau | 202.9 kg / 30.84 s | ~178.2 kg / ~27.1 s | **171.01 kg / 25.99 s** |
| ATWS, 150 s: discharged | 201.34 kg | ~177.5 kg | **170.47 kg** |
| ATWS, 150 s: pressure readout | 0.1239 MPa | ~0.113 MPa | **0.1104 MPa** |
| DBA, 60 s: discharged | 173.91 kg | ~158.7 kg | **154.01 kg** |
| against Gao & Shi's ~150 kg (drainable) | +35 % | ~+19 % | **+14 %** |
| worst step residual (ATWS / DBA) | 1.41e-10 / 1.65e-10 | unchanged | **1.41e-10 / 1.65e-10** |

**This crossed the "fishy" line written above (drainable outside 176-180
kg), so it was investigated before going on.** The prediction assumed the
CVs' 3.0 MPa mass at 30 s equals the 184.4 kg they hold at opening within
~1 %. It does not: with the pressure held, the CVs' mass follows their
temperature, and the loop heats in the 30 s lead (the modelled plant reads
3.158 MPa at the same moment). `184.40 x 3.0 / 3.158` = 175.2 kg, within
1 % of the 176.98 kg measured (the two plants' temperatures differ a
little). Not a defect: a held-pressure loop does not conserve mass, and the
ablation drains what its CVs hold.

**(c) held-pressure ablation, live (break at 60 s of the headless opening
commands, DBA scram).** Neither run was stopped: no row crossed a line
other than the one investigated above.

| t after break, s | one-node: p, MPa | one-node: out, kg | R-Z: p, MPa | R-Z: out, kg |
|---|---|---|---|---|
| 0 (first step) | 2.9904 | 0.66 | 2.9905 | 0.66 |
| 90 | 0.2385 | 184.73 | -- | -- |
| ~170 | 0.1105 | 193.23 | 0.1125 | 200.29 |

At the headless opening commands the loop has **cooled** by 60 s (core
inlet 482 K one-node, 466 K R-Z, against 523 K at opening), so the held
CVs hold more: ~201 kg (one-node) and ~208 kg (R-Z), inferred from the
drained totals. So the ablation's inventory now follows its own state,
177-208 kg in these runs, where it was 210 kg in all of them. Fission,
fuel and bed traces are unaffected (the ablation's discharge feeds only
the release channel); peak fuel 1024.60 degC at 67.9 s (one-node), the
opening's 995.03 degC (R-Z).

**(a)** nothing moved (no code change).

**Re-pins:** none. Every assertion touched by the switches is relative
(discharged against drainable, the predicted DBA curve computed from the
run's own drainable, the pressure bound 0.15 MPa). The water-ingress V&V
record (`water_ingress_against_gao_shi_and_liu_cao`, ignored, Liu & Cao
Table 8, Gao & Shi s.5.4) is now stale and marked so, not re-run
(validation hold); the relief opening ~3 h in Gao & Shi will sit further
from the model, which already opened it at 357 s.

**Suite (2026-12-03):** `cargo test --release -p outram-park-digital-twin-engine
--example htgr_sim_v1`: **346 passed, 0 failed, 28 ignored**.

## 7. The break is two-way since 2026-12-03 (`23526283c`)

The s.3 row "afterwards: ... no backflow" and the module doc's "the
pressure cannot undershoot" the cavity held for the 20-min runs above but
not for a 3 h one: an ATWS DLOFC stopped at +2913 s when the drained,
cooling primary fell to 0.1000 MPa and the R-Z core refused helium below
1 bar. Below the cavity pressure the break now admits cavity gas (as
helium at 50 degC, **ASSUMED**). Record, test and the numbers that did not
move: `lofc_atws_vs_hu2006_chen2009.md` s.4.1. Nothing in sections 2-6
moved except the plant DLOFC test's helium mass ledger (-1.4e-13 ->
-2.75e-13 kg, round-off).
