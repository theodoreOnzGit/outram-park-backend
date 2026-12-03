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

Opening inventory: **210.00 kg** at 3.0 MPa on the one-node tier, by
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
  From 210.00 kg: 0.2 MPa at 67.4 s, 0.1013 MPa at 120 s, 185.41 kg out by
  300 s; hub 149.2 K.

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
| to 0.2 MPa | 65-70 s | ~69 s | ~69 s | -- | ~100-104 s |
| pressure at +2 min | 0.101-0.105 MPa | 0.1019 | 0.1026 | "drained within 2 min" | ~0.11-0.12 |
| out by +2 min | 183-186 kg | 180.8 kg | 189.1 kg | ~150 kg | ~198-199 kg |

- **"Drained within 2 min": agrees** on both tiers (at the cavity pressure to
  within 1 kPa at +2 min), uncalibrated.
- **The mass: +21 % (R-Z) and +26 % (one-node) over Gao & Shi's ~150 kg.**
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
  first break flow **7.046 kg/s** choked (the pressure had risen to ~3.04 MPa
  in the first 30 s), 0.2 MPa at **69.2 s**, 0.10218 MPa at 150 s,
  **193.18 kg** out of 210.00 kg; worst step ledger residual **2.0e-10** of
  the step's gross; helium mass ledger **-2.9e-13 kg**.
- `an_illustrative_small_break_depressurises_more_slowly` (A_DN65/10,
  **illustrative, not an SB-LOCA definition**, gh:#1716 child 3): 0.708 kg/s
  choked, 2.337 MPa and 37.6 kg out at 60 s; ledger 4.8e-11.
- `the_primary_pressure_state_is_on_by_default`: opening inventory
  210.0000 kg; 3.0444 MPa after 2 s at the design commands (the one-node
  loop heats at opening; sealed inventory).
- Routed to the held-pressure ablation they describe (their pinned numbers
  are the prescribed curve's, unchanged): `dlofc_atws_conserves_energy_and_vents_the_published_mass`,
  `the_design_basis_dlofc_scrams_and_leaves_the_decay_heat_to_the_passive_path`.
- The ignored fixture test `matches_the_recorded_reference_baseline` is
  stale (new trace column, pressure in normal operation); not regenerated
  (validation hold).

