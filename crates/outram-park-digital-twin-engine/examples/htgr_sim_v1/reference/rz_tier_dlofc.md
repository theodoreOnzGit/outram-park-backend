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

### Results

(Added after the run; see below.)
