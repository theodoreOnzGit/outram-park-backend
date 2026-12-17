# NEE_SOON

<!-- vv-unverified-banner -->
> ⚠️ **Unverified until validated.** All code in this workspace is **unverified and untrusted** unless a specific verification & validation (V&V) case demonstrates otherwise. V&V cases are human-reviewed and are intended for journal / arXiv publication — that is the trust workflow. See the workspace `VERIFICATION_AND_VALIDATION.md` and `RESPONSIBLE_USE.md`. Not for nuclear facility operation, reactor control, safety-critical, or licensing decisions.

## Bookkeeping status

> Maintainer sign-off tracker (see the workspace `CLAUDE.md` "Bookkeeping pass" command). A crate is **complete** only once the maintainer has personally signed off on BOTH axes below.

| Axis | Status |
|---|---|
| Verification & Validation (V&V) — human-reviewed | ❌ Not yet manually checked |
| Human / user interface — human-reviewed | ❌ Not yet manually checked |

**Status: INCOMPLETE** until both axes are manually checked and cleared by the maintainer.

**NEE_SOON** — **NE**utron **E**nergy-dependent **S**imulation using
**O**pen-source **O**bject-Oriented **N**umerics. The letters are N-E-E-S-O-O-N: ~~**N**eutron ... **O**bject-**O**riented~~ **CORRECTED 2026-10-13**, the earlier lettering spelled NESOOON.

NEE_SOON is the **coupling / integration layer** of the OUTRAM PARK suite. It
does not implement transport, nuclear-data processing, or kinetics itself —
those live in dedicated crates. Instead it composes them behind a single,
human-navigable object-oriented API so a user can assemble the simulation
pieces they want without wiring the crates together by hand.

What a reader can study and challenge here is how whole historical reactors
are assembled from published descriptions: the HTR-10 pebble bed (geometry,
compositions, loading height, control rods), MSRE's first criticality,
EBR-II's fresh driver and the HTTR start-up core, each built from the open
literature, drawn as pictures for a human to check, and transported with
`outram-mc-libs`. Every comparison is kept with its predictions and its
misses, such as MSRE N-1 currently failing its 1000 pcm band. It is also where
Monte Carlo is condensed into multigroup constants for GeN-Foam, so the
hand-off between stochastic and deterministic models can be inspected.

## Knowledge in this crate

See the workspace [vision](../../VISION.md).

| Knowledge artifact | In this crate |
|---|---|
| Scientific literature | HTR-10: Şeker and Çolak (2003) for the bed, Li, Yu and Wei (2014) for the RMC and MCNP k-against-height reference, IAEA-TECDOC-1382 for control-rod worth (`iaea2003tecdoc1382part1/2` in `crates/kovan-literature/CATALOGUE.md`); MSRE: ORNL-4233 (`k_ref` 1.00080); Xin Wang's 2018 UC Berkeley dissertation, extracted in `docs/xin-wang-thesis/` with `references.md`. Per-record references are in each `verification_and_validation/<case>/README.md`. |
| Mathematical equations | `docs/xin-wang-thesis/02-methodology-sp3.md` (SP3 neutronics and reflector-corrected multi-point kinetics, from the dissertation); module docs of `src/mgxs.rs` (flux-weighted multigroup condensation, nu-scatter matrix, measured fission spectrum) and `src/power_shape.rs` (power-shape bases). The Nordheim-Fuchs prompt excursion is `teh-o-prke`'s, exposed here. |
| Source code | `src/htr10_rmc/` (HTR-10 model), `src/htr10_mgxs/`, `src/mgxs.rs`, `src/genfoam_xs.rs`, `src/coupling.rs`, `src/direct_coupling.rs`, `src/htr10_coupling.rs`, `src/mgxs_genfoam.rs`, `src/power_shape.rs`, `src/htr10_th_transient/`, `src/httr/`, `src/msre_n1/`, `src/ebr2_fresh_driver.rs`, `src/ebr2_core.rs`, `src/mc_rungs/`, `src/xin_wang_sp3_workflow/` (scaffold), and the `NeeSoon` facade in `src/lib.rs`. |
| Interactive simulations | ~~`examples/fhr_sim_v2/` (an egui FHR simulator, moved from `tampines` 2026-11-05).~~ None since 2026-12-14 (gh:#2087): the copy was deleted; the FHR simulators are the digital-twin engine's `fhr_sim_v3` and `hand-coded-fhr-sim-v2`. `src/mc_rungs/` is the model half of the rungs in `dhoby-ghaut`'s Monte Carlo web demo. Many headless CLI examples under `examples/`. |
| Visualisations | Geometry pictures drawn from the assembled models: `verification_and_validation/htr10_geometry_images/`, `htr10_dem_bed_images/`, `htr10_random_triso/`, `msre_n1_first_criticality/images/`, `power_shapes/`; plot scripts such as `htr10_endf8_kvsh_heavy_2026-10-02/keff_vs_height.py`. |
| Verification and validation evidence | `verification_and_validation/` (index in its `README.md`). HTR-10 k against loading height, ENDF/B-VIII.0, 10 000 x [5 + 135] (`htr10_endf8_kvsh_heavy_2026-10-02/`): against RMC over 11 heights, mean +52 pcm, RMS 292 pcm, max abs 525 pcm, 11 of 11 within 1000 pcm, one seed per point. MSRE N-1 (`msre_n1_first_criticality/`, 2026-11-20): k = 1.016515 +/- 0.000329, +1571 +/- 33 pcm against `k_ref` 1.00080, which **fails** the 1000 pcm band by 571 pcm. `tests/htr10_correct_physics_is_default.rs` pins the default physics. |
| Human reviews and corrections | 2 functions carry a kovan human-review stamp (`examples/htr10_rmc_keff.rs::main` and `::env_usize`, 2026-11-04). The HTR-10 entries in `docs/human-corrections-to-ai-work.md` ("A pebble bed is a POROUS MEDIUM", "A reactor core is not a slab", 2026-09-20) concern the HTR-10 models built here. Struck-through corrections in this README record the facade's wiring, the backronym lettering and the BLAS requirement. |

**Status in one sentence:** the HTR-10 and MSRE models have recorded Monte
Carlo comparisons against published references, with the misses kept; none is
validated, and the Xin Wang workflow's four stages are still placeholders.

## `no_std` + `alloc` (gh:#1640)

The default `std` feature can be turned off: the library is then `no_std` +
`alloc` and builds for bare metal
(`cargo check --release -p nee_soon --lib --no-default-features --target x86_64-unknown-none`,
gated by `scripts/check-nostd.sh`). The kinetics, the coupling and model
builders, the HTR-10 / HTTR model plans, the power-shape and MGXS (multigroup
cross-section) code build without it. What `std` carries:

- **nuclear-data loading**: reading ENDF and LEAPR tapes
  (`load_htr10_nuclides*`, `load_slots_*`, the tape resolver, the job
  processing in `data_jobs` / `parametric`), and so the routines that load
  their own data (`Htr10DirectCoupling::solve`, `run_keff`, `run_case`);
- files: the MGXS record files (`serde` / `serde_json`, whose derives are
  `cfg_attr(feature = "std", ...)`), PNG writers, case output;
- threads, the wall clock (`crate::time`: zero without it), the
  `OUTRAM_HTR10_*` switches (`crate::env`: unset without it, so every switch
  takes its default), printing, and `std` in every dependency.

`crate::path::PathBuf` is a `String` without std (a label in configs and
errors). The root workspace entry is `default-features = false`, so a member
that wants `std` asks for it.

## Status — honest summary

~~**Mostly scaffold; the prompt-excursion path is real.**~~ **CORRECTED
2026-11-27** — not mostly scaffold: `src/lib.rs` already struck this on
2026-09-19 and lists real, tested modules (`htr10_rmc`, `mgxs`, `genfoam_xs`,
`coupling`, `direct_coupling`, `power_shape`, `htr10_coupling`,
`mgxs_genfoam`), and `httr`, `msre_n1`, `ebr2_fresh_driver` and `mc_rungs`
exist besides (checked in `src/`). The scaffold is the Xin Wang workflow below.
`NeeSoon::new_prompt_excursion_model` is real, wired code — a thin pass-through
to `teh-o-prke`'s `NordheimFuchsExactTimestepper`, backed by an integration
test. ~~The nuclear-data (`njoy-outram-park-fork`) and Monte Carlo
(`outram-mc-libs`) integration points are declared as dependencies but the
coupling logic for them is future work, deliberately out of scope for this
pass.~~ **CORRECTED 2026-10-02:** both are wired for the HTR-10 benchmark.
`htr10_rmc::data::load_htr10_nuclides` processes the ENDF tapes through
`njoy-outram-park-fork`, and `htr10_rmc::keff_vs_height::run_core` transports
the assembled core with `outram-mc-libs`' hybrid tracker (examples
`htr10_rmc_keff`, `htr10_endf8_kvsh_quick`, `htr10_endf8_kvsh_heavy`). They
are not yet reached through the `NeeSoon` facade. The `xin_wang_sp3_workflow` is a documented four-stage scaffold whose
stage `run()` methods return `WorkflowError::NotYetImplemented` (each naming its
tracking bead), while carrying real Mk1 case data.

## What it composes

| Piece | Provided by | Role |
|---|---|---|
| Nuclear data / cross sections | `njoy-outram-park-fork` | energy-dependent σ(E), ν̄, χ, WMP |
| Monte Carlo transport | `outram-mc-libs` | CSG geometry, k-eigenvalue, Woodcock tracking |
| Point reactor kinetics | `teh-o-prke` | PRKE precursor / reactivity time response |
| Prompt excursion (Nordheim-Fuchs) | `teh-o-prke::nordheim_fuchs` | real-time-friendly closed-form prompt excursion + adiabatic fuel feedback, the "Prompt Excursion Layer" beneath full PRKE |
| GeN-Foam SP3 multiphysics | `outram-foam-appbuilder-lib::genfoam` | SP3 neutronics + porous-media TH + multi-region coupling (host for the Xin Wang workflow) |

## Entry point — the `NeeSoon` facade

The whole crate is reached through **one struct**, `NeeSoon`. It is the
object-oriented facade: the user constructs a `NeeSoon`, then asks it to create
the relevant simulation pieces (a data provider, a transport model, a kinetics
model, a coupled run) rather than importing each underlying crate directly.
This keeps the mental context load low — one type to learn, with
`rust-analyzer` autocompletion revealing the available pieces.

### Real, wired: `new_prompt_excursion_model`

`NeeSoon::new_prompt_excursion_model` is the one fully-wired construction path
today. It exposes `teh-o-prke`'s `NordheimFuchsExactTimestepper` — the "Prompt
Excursion Layer" of the recommended OUTRAM PARK architecture: a
real-time-friendly, closed-form model of a prompt reactivity excursion with
adiabatic fuel-temperature feedback, distinct from (and much cheaper than) full
point reactor kinetics. `NeeSoon` does not reimplement or wrap the physics; it
only exposes the constructor through the single-facade entry point.

An integration test (`prompt_excursion_model_matches_direct_teh_o_prke_construction`)
confirms the facade constructor behaves identically to calling `teh-o-prke`
directly, and that the
`chem-eng-real-time-process-control-simulator → teh-o-prke → nee_soon`
dependency chain actually compiles and runs.

```rust
use nee_soon::NeeSoon;
use uom::si::f64::*;
use uom::si::{
    heat_capacity::joule_per_kelvin, power::watt, ratio::ratio,
    temperature_coefficient::per_kelvin, thermodynamic_temperature::kelvin,
    time::second,
};

let nee_soon = NeeSoon::default();
let mut excursion = nee_soon
    .new_prompt_excursion_model(
        Time::new::<second>(1.0e-5),                          // prompt generation time Λ
        Ratio::new::<ratio>(0.007),                           // delayed neutron fraction β
        HeatCapacity::new::<joule_per_kelvin>(1.0e5),         // fuel heat capacity C_f
        TemperatureCoefficient::new::<per_kelvin>(-1.0e-5),   // fuel feedback α_f (< 0)
        ThermodynamicTemperature::new::<kelvin>(900.0),       // fuel reference temperature
        ThermodynamicTemperature::new::<kelvin>(900.0),       // initial fuel temperature
        Power::new::<watt>(1.0),                              // initial power
    )
    .unwrap();

excursion.set_external_reactivity(Ratio::new::<ratio>(1.5 * 0.007));
excursion.step(Time::new::<second>(1.0e-3));
```

## Worked coupling: the Xin Wang SP3 workflow (scaffold)

`xin_wang_sp3_workflow` is a **scaffold** of the four-stage
njoy → openmc → genfoam pipeline that reproduces **Figure 4.29** (the maximum
fuel temperature during a Mk1 PB-FHR control-rod-removal transient) of Xin
Wang's 2018 UC Berkeley PhD dissertation, *"Coupled neutronics and
thermal-hydraulics modeling for pebble-bed FHR"*
(<https://escholarship.org/uc/item/40q3985m>, open literature). Wang used
Serpent (Monte Carlo) + COMSOL (SP3 via user-defined PDEs); OUTRAM PARK
re-implements that on njoy → openmc → genfoam. The extracted methodology and
case data live in the crate's `docs/xin-wang-thesis/`.

| Stage | Type | Role | Bead |
|---|---|---|---|
| 1 | `mgxs::MgxsGenerationStage` | 8-group MGXS from ENDF via `njoy` | op-fr2.2.2 |
| 2 | `mesh_mc::MeshMonteCarloStage` | Mk1 mesh + Monte Carlo model + MGXS/power tallies via `outram-mc` | op-fr2.2.3 |
| 3 | `sp3_multiphysics::Sp3MultiphysicsStage` | GeN-Foam SP3 neutronics + porous-media TH transient | op-fr2.2.4 |
| 4 | `validation::Fig429ValidationStage` | compare vs the Fig. 4.29 reference | op-fr2.2.5 |

Every stage's `run()` is a documented **placeholder** that returns
`WorkflowError::NotYetImplemented` naming its tracking bead. No MGXS is
generated, no MC model built, no SP3 transient run, and Fig. 4.29 is **not**
reproduced. What *is* real now is the **case data** — the 8-group structure,
the transient definition, and the digitised Fig. 4.29 reference curve — so the
coupling surface compiles and each stage is a navigable, beaded Rust type. The
dependency ordering is **MGXS → mesh → SP3 → validation**; several stages are
blocked on capabilities still being built in `njoy-outram-park-fork`,
`outram-mc-libs`, and the in-progress GeN-Foam SP3 port.

```rust
use nee_soon::xin_wang_sp3_workflow::{XinWangSp3Workflow, WorkflowStage, WorkflowError};

let workflow = XinWangSp3Workflow::new();

// The case data is real and available now:
assert_eq!(workflow.mgxs().group_lower_bounds().len(), 8);

// Running any stage is a documented placeholder for now:
let err = workflow.mgxs().run().unwrap_err();
assert!(matches!(
    err,
    WorkflowError::NotYetImplemented { stage: WorkflowStage::MgxsGeneration, .. }
));
```

## HTR-10 k against loading height (gh:#501)

Two examples run the whole HTR-10 loading sweep (Şeker & Çolak 2003's bed,
N = 10 to 20 layers, ENDF/B-VIII.0) in one process and write their own
record: per-height logs, a standalone matplotlib script with the data
embedded (`keff_vs_height.py`, byte-identical for the same run), a markdown
results table and a parameters block. Each height is compared with Li, Yu &
Wei (2014)'s RMC curve (the reference) and the paper's MCNP Tables 3 and 4
(gauges) at equal ball count (gh:#472).

| Example | Statistics | Record |
|---|---|---|
| `htr10_endf8_kvsh_quick` | 2000 × [30 inactive + 70 active] | `verification_and_validation/htr10_endf8_kvsh_quick_2026-10-02/` |
| `htr10_endf8_kvsh_heavy` | 10 000 × [5 inactive + 135 active] (the paper's) | `verification_and_validation/htr10_endf8_kvsh_heavy_2026-10-02/` |

```bash
taskset -c 0-9 cargo build --release -j 8 -p nee_soon --example htr10_endf8_kvsh_quick
taskset -c 0-9 ./target/release/examples/htr10_endf8_kvsh_quick --threads 8 --out <dir>
```

Research, education and V&V only: one seed per point, not validated.

The core can also be built on an explicit pebble list, such as a DEM pour,
with `htr10_rmc::explicit_bed::assemble_explicit_triso_from_centres` (added
2026-10-05; geometry drawn in
`verification_and_validation/htr10_dem_bed_images/`, no validated `k` on it).

## Historical reactors and the Monte Carlo rungs (gh:#1735, moved here 2026-11-25)

Maintainer, 2026-11-24: "the code for the rungs shld live in nee soon, then
used in dhoby ghaut/the digital twin engine lib"; HTR-10, MSRE and EBR-II's
high-fidelity files live in `nee_soon` and `dhoby-ghaut`. Moved verbatim
(only paths changed); every moved test and pin passes unchanged.

| Module | What | Moved from |
|---|---|---|
| `msre_n1` (+ `tallies`) | MSRE first criticality (N-1, gh:#1128): the full-core model, `Study`, the reference k; the engine re-exports it as `msre::first_criticality` | `outram_mc_libs::vv::msre_n1` (gh:#1737); examples `msre_n1_first_criticality`, `msre_n1_parameter_images` and the record `verification_and_validation/msre_n1_first_criticality/` came with it |
| `ebr2_fresh_driver` (`std`) | EBR-II MARK-II fresh driver subassembly (gh:#1329) | `outram-mc-libs/examples/common/ebr2_fresh_driver_model.rs` (gh:#1737), with `examples/ebr2_fresh_driver_kinf.rs`, `tests/model_ebr2_fresh_driver.rs` and the record `verification_and_validation/ebr2_fresh_driver/` |
| `mc_rungs` | the model half of the Monte Carlo web demo's rungs: `CsgModel`, `godiva`, `jemima`, `hst009`, `natu`, `triso`, `ugraphite`, `lumped`, and `htr10_core` (bed codes, the DEM bed cut, the reader's pour, the recorded lattice / DEM-bed k) | `dhoby-ghaut/examples/monte_carlo_web/` (gh:#1742); the GUI half and the data builders stay there |

Not moved yet (gh:#1742): `lct008`, `dhshort` and the HTR-10 fuel-zone rung,
which build their models from `outram-mc-libs/examples/common/` files.

## What belongs here / what does not

- **Belongs here:** orchestration, the object-oriented facade, cross-crate glue
  types, ergonomic constructors, coupling schedules, and any *new* user-facing
  functionality that only makes sense once the pieces are joined.
- **Does NOT belong here:** raw physics kernels. New cross-section code goes to
  `njoy-outram-park-fork`; new transport code to `outram-mc-libs`; new kinetics
  to `teh-o-prke`. NEE_SOON only *exposes and integrates* them.

All public physical quantities exchanged across the API are dimensioned via
`uom`, never bare `f64`.

## Build & test

Always `--release` (workspace rule). ~~System OpenBLAS is required (pulled in via
`outram-mc-libs`); on Debian/Ubuntu `sudo apt install libopenblas-dev`.~~
**CORRECTED 2026-10-02:** no BLAS is needed. Neither `nee_soon`'s nor
`outram-mc-libs`' `Cargo.toml` has a BLAS dependency (the crate `CLAUDE.md`
made the same correction on 2026-09-17).

```bash
cargo build --release -p nee_soon
cargo test  --release -p nee_soon
```

## License

~~GPL-3.0~~ **AGPL-3.0-only** (relicensed 2026-10-20, gh:#973). Member of the OUTRAM PARK workspace (`crates/nee_soon`).

## Copyright

Copyright (C) 2026 Ong Kay Chen Theodore, Professor Per F. Peterson,
University of California, Berkeley Thermal Hydraulics Lab,
Singapore Nuclear Research and Safety Institute (SNRSI),
National University of Singapore (NUS), Repository Contributors.
