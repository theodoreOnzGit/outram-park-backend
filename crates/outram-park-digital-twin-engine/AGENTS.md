# AGENTS.md


Guidance for Claude Code (and other AI assistants) working in the
`outram-park-digital-twin-engine` crate. The workspace-root `CLAUDE.md` applies
in full — this file adds only what is specific to this crate.

## GUI style guide (HARD RULE, 2026-12-16)

This crate's GUI follows the workspace GUI style guide in
[`crates/bugis/AGENTS.md`](../bugis/AGENTS.md) ("GUI style guide: BUGIS is
the central GUI library"), which binds here in full (maintainer: "every gui
crate should use BUGIS"). Take colours from `bugis::Theme`, sizes and
controls from `bugis::style` (never a literal font size), and shared
widgets from bugis; extend bugis rather than styling a view locally.

## Reactor geometry is DRAWN for a human to check before it is trusted (HARD RULE)

**Maintainer direction, 2026-09-25.** Binds this crate. The same rule is in the
`CLAUDE.md` of `outram-mc-libs`, `nee_soon`, every `outram-foam-*` crate and
every crate downstream of them; a crate that newly depends on one of those
takes the rule into its own `CLAUDE.md` (check with `cargo metadata`).

**Whenever you build or change a complex reactor geometry** — CSG cells and
surfaces, lattices, pebble beds, TRISO particles, reflector zones, control-rod
bands, a CFD/FEM mesh, anything a solver will transport or integrate through —
**draw it, as images a human can open (PNG, or JPG/SVG), and hand them over**
before any result computed on it is reported as more than tentative.

- **Draw what the solver sees, not what you meant.** Render from the ASSEMBLED
  geometry (cell / material lookup at each pixel, or the mesh itself), never
  from the named constants. A picture of the constants hides exactly the
  defects this rule exists to catch.
- **Minimum set:** an axial slice (R-Z / x-z) of the whole model; radial (x-y)
  slices at the heights that matter; and, for nested geometry, zoomed slices at
  every level down to the smallest (pebble, TRISO particle). Colour by
  material, with a legend and the key dimensions marked.
- **Commit the images with the change** (beside the V&V record or the
  manuscript package) and point the human at them by path in your summary.
  Regenerate them whenever the geometry changes.
- **Say what you checked in them, and what you could not** — an image nobody
  was told to look at checks nothing.

**Why.** On 2026-09-24/25 the HTR-10 model carried, at once: a bottom reflector
mirrored from the top and up to 107 cm short; a core cavity that grew with the
bed; pebbles interpenetrating by 1.1 cm with 4.8 % of core carbon clipped away
(gh:#309, #310); and a TRISO lattice holding 8240 particles while reporting
8340 (gh:#316, +353 pcm). Every run completed with green diagnostics. Each was
found by looking at the built geometry, not by the eigenvalue.

**Tools.** ~~`outram_mc_libs::geometry::plot` samples a slice of an assembled
CSG geometry; OpenMC-parity image output (PNG/JPG) is the preferred path once
it lands.~~ **UPDATED 2026-09-25 — it has landed (gh:#268):**
`outram_mc_libs::geometry::plot` is a port of OpenMC's plotter that writes PNG
directly — slices, wireframe and solid ray traces — verified pixel-for-pixel
against `openmc --plot`
(`crates/outram-mc-libs/verification_and_validation/geometry_plotting/`).
`render_material_slice` draws a material-coloured slice with a legend and cm
axes in one call; `crates/nee_soon/examples/htr10_geometry_images.rs` is the
worked example. For meshes, plot the mesh itself (cells, patches, zones).

## What this is

The reusable **visualization framework** for OUTRAM PARK digital twins, plus
the offline example simulators built on it (`htgr_sim_v1`, ~~`fhr_sim_v2`~~
`fhr_sim_v3` (the agentic FHR, renamed 2026-12-14) and `hand-coded-fhr-sim-v2`
(the pre-agentic FHR record, gh:#2087),
`distillation_sim_v1`, plus the `widget_studio` example and the
`ciet_educational_simulator_v2` / `ciet_v2_opcua_client` binaries, and since
2026-10-17 the `ciet_web` example: CIET v2's own stepper as wasm for the
browser demo in `web/ciet/`, gh:#924), and since 2026-11-14 the `msre_web` example: the museum MSRE simulator in `web/msre/`, `msre::session` and `msre::moltres_drift::LoopDrift` on a Web Worker, gh:#1569/#1570/#1575; the plant paces itself on the worker's clock with a salt-freeze guard, gh:#1573; a Core k_eff tab runs `nee_soon::msre_n1::Study` (~~`vv::msre_n1::Study`~~ in `outram-mc-libs` until 2026-11-25, gh:#1737) on a pool of workers through `dhoby_ghaut::mc_web`, gh:#1571/#1572, and measures the fuel and graphite coefficients the reader can send to the plant, gh:#1574; since gh:#1578 the engine, workers and pool are the library's `msre::web`, and the example holds only `main`, the app and the drawing), and since 2026-11-24 the `ebr2_web` example: the museum EBR-II SHRT-17 / SHRT-45R simulator in `web/ebr2/`, on the library's `ebr2::session` and `ebr2::web`, gh:#1741). It
turns physics state into on-screen process objects: cell count drives displayed
cells, temperature drives cell colour, mass flow drives tracer direction,
residence time drives tracer travel time.

| Composes | Crate | Role |
|---|---|---|
| Thermal-hydraulic physics | `tampines` | component state to visualize |
| Reactor-vessel / instrumentation | `nee_soon` | neutronics/kinetics state to visualize |
| Process control | `chem-eng-real-time-process-control-simulator` | controller state to visualize |

`htgr_sim_v1`'s source-term chain additionally pulls in **dev-dependencies**,
example-only (re-checked against `Cargo.toml` 2026-09-29, after the merge into
`develop`): `boon-lay` (TRISO-ATOPS release), `bishan` (reactor-building CV,
gh:#400), `changi` (Gaussian puff + activity layer, `gpu` feature),
`buangkok` (the Map tab's INDICATIVE dose rate, `physics::dose_rate`),
`teh-o-prke` (kinetics, decay heat) and `outram-park-fork-offbeat` (UO2 and SiC
`c_p`). **Added 2026-09-30 (#453):** `sembawang`, for the Map tab's
Bounding air ingress comparison (`physics::bounding_air_ingress`, which calls
`sembawang::lwr_comparison::bounding_comparison`). ~~`buangkok` (dose) is **not** a dependency: nothing in this crate
converts a release to a dose (gh:#375).~~ **CORRECTED 2026-09-29**: the
dose-rate map (b03e5cc33b) added it; the dose rate is research-grade and
indicative only.

## The one rule that matters most here

**No new physics in this crate's library.** If a visualization needs a physical
quantity `tampines`/`nee_soon` do not yet expose, add it *there*, not here.
~~`src/` is presentation only: visual wrappers, colour maps, tracer kinematics,
and the app scaffold.~~ **CORRECTED 2026-09-29** — checked against `src/`:
`src/` is presentation plus **infrastructure**, with ~~one physics-data module~~
**two physics modules (CORRECTED 2026-11-10, gh:#1330: `msre/` added)**:

- **`htr10/`** holds *cited* HTR-10 design constants and packed-bed closures
  (KTA pressure drop, ZBS bed conductivity, IAEA benchmark eigenvalues), each
  with a test that reproduces its published value (bead `op-jyyp`). It is the
  sanctioned exception, and its rule is its own module doc's: nothing uncited
  goes in, and no solver loop or transient model goes in.
- **`ebr2/`** (since 2026-11-10, gh:#1331) holds cited EBR-II SHRT-17 /
  SHRT-45R benchmark data **and a lumped stepping model** (`ebr2::model::
  Ebr2Model`). It is a second maintainer-directed exception, with a wider
  scope than `htr10`'s: the maintainer asked for EBR-II "in library so I can
  build web simulations from the outram-park metacrate" (2026-11-10). Its
  rules are in its module doc:
  - every number is cited, derived and labelled, or a required caller input;
  - the coupling is derived and run uncalibrated;
  - status NOT VALIDATED;
  - V&V record in `docs/ebr2_library.md`.
- **`msre/`** (2026-11-10, gh:#1330; maintainer direction on gh:#1317: "I
  would like to have MSRE and EBR-II in library so I can build web
  simulations from the outram-park metacrate") is the third sanctioned
  exception (after `htr10/` and `ebr2/`), and unlike `htr10/` it **does** hold a transient model:
  `msre::model::MsreModel`, a GUI-free stepping simulator integrating
  ORNL-TM-1070's equations with ~~`teh-o-prke`'s circulating kinetics~~
  (**CORRECTED 2026-11-10, gh:#1332:** `msre::circulation`'s variable-flow
  kinetics, bit-identical to `teh-o-prke`'s at full flow), plus
  cited constants (`msre::design`) and re-exports of the workspace's MSRE
  V&V pieces. Its new physics (absolute temperature levels) ran uncalibrated;
  record in `docs/msre_library.md`. NOT VALIDATED.
- `headless/`, `ascii/` (since 2026-11-02 in `bugis`, re-exported here) and the OPC-UA layers (`opcua_core`, `ciet_opcua`,
  `htgr_opcua`) are infrastructure, not physics.

The rule itself stands: no *model* physics in `src/`, except where the
maintainer has directed it for a named module (`ebr2/`, 2026-11-10).

The examples are the exception — `examples/htgr_sim_v1/physics/` is that
simulator's *own* lumped plant model, which is allowed to own its correlations.
Even there, pull real property data from the workspace libraries
(`outram-park-fork-coolprop`, `tampines-steam-tables`) rather than hardcoding
constants.

## PHYSICAL CORRECTNESS IS THE FIRST PRIORITY IN THIS SIMULATOR (HARD RULE)

**Maintainer direction, 2026-09-17, stated in these words: "I want the models
physically correct in this simulator, this is the most important thing."**
Where physical correctness conflicts with anything else — a passing test, a
tidy interface, a convenient constant, a deadline, a number that matches a
published figure — **correctness wins and the other thing changes.**

This outranks the rest of this file. It does not outrank the workspace
compliance rules (`RESPONSIBLE_USE.md`, `DATA_POLICY.md`), which are about
what may be modelled, not how well.

### What this requires, concretely

- **Derive from physics; never calibrate to the answer.** Compute a quantity
  from geometry, material properties and the governing equation, then compare
  it to the published value as a **check**. Tuning a free parameter until the
  model reproduces the reference destroys the only evidence that the model is
  right — the agreement becomes a restatement of the input. A 13 % or 40 %
  disagreement that is *honestly derived* is worth more than an exact match
  that was fitted, because only the first one can be wrong.
- **Every transfer path carries all of its real mechanisms.** If a leg
  conducts, radiates and convects, model all three or state in the doc comment
  which is omitted and why. Radiation is the usual casualty: it goes as `T⁴`,
  so a constant `UA` fitted at one temperature is silently wrong everywhere
  else — and a transient exists precisely to leave the design point.
- **Put transfer terms inside the control volume's own balance**, implicitly,
  not as an adjustment to its source. A `−UA(T − T_nb)` on the matrix diagonal
  is self-limiting at any timestep; the same quantity subtracted from `Q`
  outside the solve can drive the source negative and needs guarding. If a
  term needs a guard to stay physical, the formulation is wrong — fix the
  formulation, do not add the guard.
- **Label every invented or fitted number as such, at its definition.** A
  placeholder that reads like a measurement will be cited as one. Say what
  would replace it.
- **A model that cannot answer the question must say so.** A lumped bed node
  gives a volume average, so it cannot be compared to a peak-fuel limit. State
  the limitation where a reader meets the result, not only in a design doc.

### Evidence (2026-09-17)

Three defects in one session, all of which passed their own tests:

| Defect | What was wrong |
|---|---|
| Decay-heat loss subtracted from `Q` (`physics/mod.rs`) | Not a CV coupling — could make the fission source negative, and corrupted the LTNE solid/fluid split. Belongs on the matrix diagonal. |
| `UA` sized against a ~200 K ΔT instead of the ~627 K core-to-RCCS ΔT | 3× too conductive; drained the core and walked the secondary to the triple point. Arithmetic, not structure — good structure did not catch it. |
| Two of four chain legs had **no radiation term**, only fitted constant `UA`s | The legs with the highest temperatures were the ones missing `T⁴`. Fitted at 950 K, wrong everywhere else. |

A fourth was proposed and rejected by the maintainer in the same session:
calibrating an effective axial length until the chain reproduced the published
206 kW. It would have matched exactly and proved nothing.

**Planned future exception (maintainer direction, 2026-08-17, not yet in
force — see `op-76hu`).** Once a given example's reactor model or widget is
implemented, tested, AND verified working and physically accurate by a
**human** (not just passing its own AI-written tests — see "Human review
caught what the tests did not" below), it is meant to be promoted from
`examples/*/physics/` (or wherever it lives) into `src/` as real library code,
the same standard for every example model and widget in this crate, not only
HTGR. **This rule stays "no new physics in the library" until that promotion
trigger fires for a specific model** — do not move any example physics into
`src/` on your own initiative; the human-V&V half of the trigger cannot be
satisfied by an AI assistant.

## htgr_sim_v1 is NOT in validation yet: do not re-run validation checks (HARD RULE)

**Maintainer direction, 2026-09-29: "no need to measure settled power
baseline until we validate the htgr_sim_v1. don't waste time. ignore the test
until i say we are doing validation work."**

Until the maintainer says validation work on `htgr_sim_v1` has begun, **do
not** spend time re-measuring or regenerating its validation-type numbers
after a change:

- the settled full-power state (power, bed/fuel temperatures);
- the loss-of-forced-cooling ATWS results (#320, including
  `lofc_atws_at_the_published_test_condition` and the other long `#[ignore]`d
  transients);
- the passive-chain comparison against Hu et al.'s 206 kW;
- `reference/baseline_default_commands.csv` regeneration and its fixture test;
- comparisons against published source-term tables (Liu & Cao Tables 2, 3
  and 8) beyond what a new model's own V&V doc first needs.

**Still required on every change:** the normal (non-ignored) release suite,
the conservation tests (the energy ledger and activity ledgers), and the
physical-invariant tests (second law, bounded temperatures). Those check that
the code is correct. They are not validation, and this rule does not relax
the physical-correctness rule above.

**When a change makes a recorded validation number stale,** do not re-run it.
Add a one-line note next to it:
`not re-measured since <commit>; pending validation work`. That keeps the
"never quietly repair a published number" rule without spending the time.

**This is lifted only by the maintainer**, in so many words. It is not
inferred from a change being "large", nor from a number looking wrong.

## FHR simulators: the prompt-supercritical opening is accepted (maintainer, 2026-12-14)

**Maintainer direction, 2026-12-14:** "no need lah for fhr_sim_v3, or v2 for
that matter, record this for me. The rationale is cos it is just a demo. Not
meant to show transients yet."

`fhr_sim_v3` (and the hand-coded `hand-coded-fhr-sim-v2`) open from 500 °C
fuel, 567 K below the fuel-feedback reference temperature, so the plant goes
prompt supercritical in its first 0.1 s (first headless run of `fhr_sim_v3`,
2026-12-14: 526 MW and fuel at 1086 °C at t = 0.1 s, settling near 31 MW and
~800 °C by 30 s; gh:#2087). **This is accepted, not a defect to fix:** the FHR
simulators are demonstrations of a running plant and are not meant to show
transients yet. Do not propose changing the opening state, do not file it,
and do not ask the maintainer about it again. It stays recorded where a
reader meets it (the README's `fhr_sim_v3` section) so nobody takes the
opening seconds for a modelled transient. This acceptance is for the FHR
simulators only; `htgr_sim_v1`'s opening rule below is unchanged.

## Empty precursors at opening are fine: do not raise them (maintainer, 2026-10-19)

**Maintainer direction, 2026-10-19:** starting `htgr_sim_v1` with **no
delayed-neutron precursors is fine** (`physics/kinetics.rs`, "The
delayed-neutron precursors start EMPTY"). It is not an issue worth worrying
about: do not file it, do not propose seeding the precursors at equilibrium
because of it, and do not ask the maintainer about it again.

~~"...and so is the opening transient that follows from it and from the rods
at 0.30, including the peak fuel temperature indicator reading about 2334 K
(~2060 °C) at t ≈ 0.4 s after a fresh launch."~~ **CORRECTED 2026-10-19, same
day, by the maintainer:** "precursors is fine but 2060 is not, needs to be
below 1600". A peak kernel above **1600 °C** (the TRISO limit) on opening is
a defect, not an accepted feature. It comes from the opening excess
reactivity (`physics/mod.rs`, "THE OPENING STATE IS ~13x PROMPT CRITICAL"),
not from the empty precursors. Fix the cause by its physics, never by
clamping the indicator or tuning toward 1600 °C.

**Fixed 2026-10-19 (gh:#970), with the maintainer:** the core graphite and
fuel open at ~~1500 °C~~ **1000 °C** (`OPENING_CORE_TEMPERATURE_K`), just
below the ~1006 °C bed the bank settles at. No spike; 3.4 MW at 30 s,
maximum 9.6 MW near 60 s, peak kernel 1027 °C, settled ~5.9 MW. (1500 °C,
tried first, sat at zero power for ~10 min; 800 °C spiked to 186 MW.)
Pinned by
`physics::tests::a_fresh_plant_opens_without_a_spike_and_below_the_triso_limit`.

## ANIMATION IS DERIVED FROM PHYSICS, NEVER HARDCODED (HARD RULE)

**Maintainer direction, 2026-09-21, stated in these words: "never hardcode —
that is a shortcut that is never to be done in this engine", in terms of
animation.**

Every animated quantity in this crate must be **computed from the physics
state the caller supplies**. Concretely:

- **Direction of travel comes from the sign of the mass flow.** Never from the
  layout, never from a constant, never from "this is the return leg so it runs
  the other way", and never from which end the artwork happens to start at.
- **Speed comes from the residence time** — a mark crosses the run in exactly
  one residence time (`1/residence_time` of the run per second). Never a fixed
  points-per-second, never a frame counter, never a rate picked to look right.
- **Rotation, phase, amplitude and any other motion follow the same rule** — a
  pump impeller turns at its own shaft speed, not at a nominal rate.

### Why this is a hard rule and not a preference

**An animation that is hardcoded cannot be wrong on screen, so it can never
reveal a fault.** That is the whole failure: it does not merely fail to help,
it actively misleads. A hardcoded direction keeps animating a plant state the
model no longer has, and it keeps doing so most confidently in exactly the
situations the operator most needs to see — a circulator trip, a reversed
natural-circulation leg, a stalled loop. A tracer that is still marching in a
LOFC transient is a lie drawn on top of a correct model.

The inverse is what makes this crate worth anything: when direction and speed
are derived, **the animation is a readout**. Raise the helium flow and the
tracers visibly speed up. Trip the circulator and they stop. Reverse the flow
and they reverse. None of that needs any extra code — it falls out of having
refused the shortcut once.

This is not a new idea here, it is the crate's founding one, promoted to a
hard rule because it was broken: the top of this file already says the engine
turns physics into process objects where *"mass flow drives tracer direction,
residence time drives tracer travel time"*.

### Worked example — the coaxial duct, 2026-09-21

`CoaxialDuctVisual` (~~`src/components/pipe.rs`~~ `crates/bugis/src/components/pipe.rs` since 2026-11-02, gh:#1112; it stayed there as art on 2026-11-05, when the physics-backed `PipeVisual` came back to this crate's `src/components/pipe.rs`) draws two streams sharing one
duct body. The first draft hardcoded the annulus as *always* running opposite
to `screen_vector`, reasoning that a coaxial duct is built for counter-current
flow and the inner stream defines the axis. It even documented the assumption,
which made it look deliberate rather than wrong.

It was wrong. `screen_vector` is the duct **axis**, not a flow direction. The
correct version takes each stream's direction from the sign of **its own**
`PipeScalars::mass_flow`, so counter-current motion is a *consequence* of the
state the caller passes rather than something the widget imposes. What that
bought, immediately and for free:

- a co-current duct, or one stream stalled, now draws correctly;
- **a flow that reverses in a transient reverses its tracers** — which for the
  HTR-10 hot gas duct is precisely the LOFC behaviour the simulator exists to
  show.

### How to comply

If you are about to write a literal that decides **which way** something moves
or **how fast**, stop — that is the defect. Ask which physical quantity the
caller already has that determines it, and take it from there. If the caller
does not yet expose that quantity, add it to their state (or to the widget's
scalar interface), rather than guessing it here.

A hardcoded *geometry* — where a nozzle sits, how thick a wall draws — is a
different thing and is fine, provided it is derived from the artwork's own
rectangle rather than eyeballed in screen coordinates. This rule is about
**motion**.

### The only two ways a hardcoded value is permitted

**Deriving from state is the default. Hardcoding is the exception, and it must
be one of these two — never a silent third.**

1. **The maintainer asked for it.** If the maintainer specifies a hardcoded
   value, hardcode it. Record in the doc comment that it was their call and
   when, so the next reader does not "fix" it back.
2. **You can justify it with physically correct reasoning, written down.** A
   constant is acceptable where the physics genuinely makes it constant, or
   where the quantity is a drawing parameter with no physical counterpart at
   all. The justification goes in the `///` doc comment, next to the value,
   and must say *why the physics makes it so* — not merely that it looks right.

**"It looks right", "it is close enough", "the real one is usually like this",
and "the caller does not expose it yet" are NOT justifications.** The last one
is a task: expose the quantity.

**State honestly which of the two you used**, and if a value is an indicative
drawing choice rather than a plant dimension, say so at the point of use so it
cannot be quoted back as data. `CoaxialDuctGeometry::htr10_hot_gas_duct` is the
shape to follow: the 300 mm and 900 mm bores are cited plant dimensions, while
the insulation thickness is marked as an indicative drawing fraction precisely
because no source states it, and the duct length is deliberately absent from
the type for the same reason.

## Every egui simulator ships a headless mode (HARD RULE)

**Any example or binary with an egui/eframe GUI MUST also provide a headless
execution path** that runs the underlying model with no window, no event loop
and no GUI thread, and emits a machine-readable trace on stdout.

```
cargo run --release --example <sim> -- --headless [steps] [sample_every]
```

**WHY: a GUI-only simulator cannot be tested, and cannot be trusted.** An agent
or a CI job cannot open a window, so without this the model can only be checked
by a human watching it — which means in practice it is not checked at all. Every
claim about what the simulator does becomes unfalsifiable.

It also makes a specific, recurring class of bug invisible. `htgr_sim_v1`'s
`PlantCommands::default()` was documented as starting *"near steady state
rather than on a prompt excursion"*. The first headless run ever taken of it
(2026-09-06) showed power **overshooting to 27.8 MW — roughly 2.8x nominal —
before settling near 8.1 MW**, with the bed temperature still drifting downward
1200 s in. The docstring was wrong and had been wrong unnoticed, because nobody
could run the thing without watching it.

**Requirements:**

- **No GUI, no window, no event loop, no spawned physics thread.** The headless
  path drives the model directly.
- **Deterministic.** No wall clock, no RNG seeded from time, no I/O inside the
  loop. Same config in, byte-identical trace out. Assert this in a test — it is
  the property every committed fixture depends on.
- **Machine-readable output**, CSV or equivalent, with a stable header and fixed
  precision so a committed fixture diffs cleanly.
- **A regression test that calls the headless path directly**, not through the
  GUI.
- Where the model can leave physical range, assert bounds in that test. Loose
  bounds that catch divergence are worth far more than none; **this is a
  harness check, not physics V&V, and must not be described as validation.**

**This is a precondition for declaring any simulator's behaviour, not an
optional convenience.** A simulator without a headless mode has no reference
baseline, so it cannot be refactored safely and cannot be shown to still work
afterwards.

**Exception: the pre-agentic hand-coded FHR simulator** (maintainer,
2026-12-14: "fhr_sim_v2 is an exception, priority is pre-agentic legacy
record keeping"). `examples/hand-coded-fhr-sim-v2/`, the hand-coded
`fhr_sim_v2` restored from `d58e02867` (gh:#2087), is kept as a record of the
pre-agentic simulator and does **not** get a headless mode: adding one would
put agentic code into the record. Only the changes its dependencies forced
are made to it, and they are listed in its `main.rs` header. The exception
covers that copy only, not the agentic ~~`examples/fhr_sim_v2/`~~
`examples/fhr_sim_v3/` (renamed 2026-12-14, maintainer: "agentic fhr_sim_v2
should be a v3 now, it shld have headless mode"), which has one:
`--headless [steps] [sample_every]`, one step = 100 kinetics steps of 1 ms
then one 0.1 s thermal-hydraulics step, tested in `examples/fhr_sim_v3/headless.rs`.

This rule applies to **every** egui/eframe simulator in the workspace, not only
this crate's. It moved here from the workspace `CLAUDE.md` on 2026-09-21; the
other crates with GUI simulator examples (`tuas_boussinesq_solver`,
`tampines-steam-tables`, `teh-o-prke`, `boon-lay`, and `tampines`,
`outram-park-fork-cfmesh`, `dhoby-ghaut`, which have no `CLAUDE.md` yet)
fall under it too.


### Watch headless runs live, and stop on fishy physics (HARD RULE)

**Maintainer direction, 2026-12-01:** "if the physics is fishy, u can stop
the simulation halfway to do corrections"; "make this a hard rule ... when
testing simulators headless".

When you run a simulator headless to test or diagnose it:

- **Stream the trend while it runs.** Print or log rows at a regular
  simulated interval (power, the heat balance terms, the temperatures that
  matter) and read them as they arrive. Do not leave a long run going and
  look only at the end.
- **Stop the run as soon as the physics looks fishy.** For example: a
  temperature moving the wrong way for the heat balance, a sink larger than
  it can be, a second-law violation, or a number far from the design point.
  Do not wait for the run to finish. Stop it, find the cause, correct it,
  and run again.
- **Write the expectation down before the run** (what each trend should do
  and why), so "fishy" is a comparison with a prediction, not a feeling.
- **Report what you saw and where you stopped**, including the rows that
  showed it, even when the correction is not made yet.

**The instrument (2026-12-01):** the engine has two run modes,
`run_mode::RunMode::{Headless, Gui}`. Headless writes the live trend log
(`trend_log::TrendLog`, one CSV row per plant second, flushed every row,
default `<temp>/outram-park-trends/<sim>.csv`, moved or disabled by
`OUTRAM_TREND_LOG`); the GUI has no log. Watch it with `tail -f`.
`htgr_sim_v1 --headless [steps] [sample_every] [--dlofc-at <s> |
--dlofc-scram-at <s> | --lofc-at <s>]` is the worked example (`--lofc-at`,
the pressurised LOFC without scram, added 2026-12-03).

This does not relax the validation hold above: it is about catching broken
physics early, not about re-measuring validation numbers.

### PLOFC and DLOFC transient tests come with power AND temperature graphs (HARD RULE)

**Maintainer direction, 2026-12-03:** "I want power graphs and temperature
graphs. Make it a hard rule for any PLOFC DLOFC transients when I ask for
tests."

Whenever the maintainer asks for a test or run of a **pressurised LOFC
(PLOFC, `--lofc-at`)** or a **depressurised LOFC (DLOFC, `--dlofc-at`,
`--dlofc-scram-at`)** transient, in `htgr_sim_v1` or any other HTGR
simulator in this workspace, the hand-off includes, as PNG images:

- **Power graphs**: fission power and decay heat against time after the
  trip, relative to the pre-trip power. Show a short window (the first few
  hundred seconds) and the whole run, with a log scale where the power spans
  decades. Overlay any measured or published reference data the run is
  compared against.
- **Temperature graphs**: at least the peak fuel (kernel) temperature, the
  centre fuel or hottest zone, the bed or moderator, and the RPV, against
  time, with the TRISO 1600 °C limit marked.
- **Every run on the same axes** when several runs are compared (tiers,
  ablations, PLOFC against DLOFC), each labelled with its flags and its
  pre-trip power.

Commit the images, and the script that draws them, beside the run's record,
and send them to the maintainer. A table of numbers alone does not satisfy
this rule. The figures in
`examples/htgr_sim_v1/reference/lofc_atws_vs_hu2006_chen2009/` are the
pattern.

## HTGR simulators: the peak-fuel corner keeps clear of the steam generator (HARD RULE, 2026-12-01)

**Maintainer direction, 2026-12-01 (gh:#2036, epic gh:#2035):** "make it a
feature in the htr10 and any future htgr simulator that the bottom right (or
top right) of the plant diagnostics page shld be the peak fuel temp graph
(depending where steam generator is, so that graph doesn't obscure it)".

- **Every HTGR simulator's plant page** (`htgr_sim_v1`, the HTR-10 web
  simulator, any future one) lays the live peak fuel temperature, large, over
  its graph against time, in a corner of the main view.
- **Use the shared component**, `components::peak_fuel_corner`
  (`draw_peak_fuel_corner`, `corner_size`, `choose_corner`, `fit_corner`); do not copy its
  layout into a simulator.
- **The corner is bottom right, or top right when the steam generator as
  drawn lies under the bottom right** (the corner it overlaps less; bottom
  right on a tie). Pass the steam generator's on-screen box every frame:
  for the HTR-10 plant, `bugis::components::htr10_plant::draw_htr10_plant_layout`
  reports it. Pinned by `peak_fuel_corner::tests`.
- **The size is the maintainer's** (2026-12-01): 38 % of the view's width
  (220 to 400 points) and 36 % of its height (180 to 280). Changing it needs
  the maintainer.
- **Shrink to fit when neither corner is clear** (maintainer, 2026-12-01,
  after the landscape phone screenshot, where the steam generator runs the
  height of the view): `fit_corner` takes the largest panel, down to
  `COMPACT` (the value only, no graph), that is clear of it in either
  corner; the graph shows only while the panel is at least `GRAPH_MIN`.
  Screenshots: `docs/htgr_screenshots/peak_fuel_corner_*.png`.

## Module layout

| Module | Contains |
|---|---|
| `animation/` | Tracer kinematics: `TracerTrain`, `residence_time_from_flow`, `FlowTracer`/`TravelTime`. **Must stay `egui`-free** — it is the only module that builds for Android. **MOVED 2026-11-02 (gh:#1112)** to `bugis::animation` (feature `animation`), re-exported here as `animation`; `src/animation/` keeps only the kovan review records. Android check: `cargo check --release -p bugis --no-default-features --features animation --target aarch64-linux-android`. |
| `color_maps/` | Ported hot/cold + steam-quality colour functions (and `crameri`). Real, already-validated code — do not "improve" the maps; call sites depend on the exact values. ~~**Since 2026-11-02 thin `egui::Color32` wrappers over `bugis::colour_maps`** (the maps, the Crameri tables and their `References.md` moved there byte for byte); the tests here still pin the colours.~~ **MOVED AGAIN 2026-11-02 (gh:#1112):** the `Color32` wrappers and their tests are now `bugis::colour_maps::color32` (feature `egui`), with the widget art that calls them; re-exported here as `color_maps`. `src/color_maps/` keeps only the kovan review records. |
| `components/` | One file per visual process object, each composing its physics counterpart plus visual-only fields and an `egui::Widget` impl. ~~**MOVED 2026-11-02 (gh:#1112)** to `bugis::components` (feature `widgets`), re-exported here by `src/components/mod.rs`. Only `excursion.rs` stays here, because it reads `htr10::design`'s cited fuel-temperature limits (physics data).~~ **CORRECTED 2026-11-05** (maintainers: "bugis should be standalone"; "widget art can live in bugis, the combination of logic and art can live inside the digital twin engine"): the widget library is split. The art stays in `bugis::components` and is re-exported here; the widgets that hold a physics component (`PipeVisual`, `PipeComponent`, `ValveVisual`, `ReactorVesselVisual`, `CondenserVisual`, `CoolingTowerVisual`, `HeatExchangerVisual`, `PumpVisual`, `SteamGeneratorVisual`, `TurbineVisual`) and `ReactorArchetypeKinetics` / `HeatExchangerKindArrangement` live here, beside `excursion.rs`, and draw through bugis's `*Art` types. bugis depends on no physics crate. |
| `app_scaffold/` | `SharedState`, monitored physics threads, panel dispatch, crash modal. **MOVED 2026-11-02 (gh:#1112)** to `bugis::app_scaffold` (feature `app_scaffold`), re-exported here as `app_scaffold` (ungated, as before); `src/app_scaffold/` keeps only the kovan review records. |
| `htr10/` | Cited HTR-10 design constants and packed-bed correlations (`design`, `kta`, `zbs`, `neutronics`), each with a test against its published value. GUI-free and not target-gated. Not validated. |
| `ebr2/` | Cited EBR-II SHRT-17 / SHRT-45R data (`design`, `shrt`, `kinetics`, `pump`) and `model::Ebr2Model`: point kinetics and fast-reactor feedback (`teh-o-prke`, a normal dependency since 2026-11-10), a lumped fuel / core / IHX / pool model with TUAS sodium, stepped by `step(dt)` for web simulations (gh:#1331). GUI-free, not target-gated, builds for wasm32. `csv_equality` pins the data to `reference-data/ebr2/`. Since gh:#1741 also `session` (operator commands: pump-speed and intermediate-flow overrides, external reactivity; plain-number snapshots with the feedback terms; the t = 0 comparison with the cited initial conditions; the deterministic headless CSV; a guard that holds the plant when a step fails; MSRE's `Pacer` reused; no physics of its own) and `web` (the `ebr2_web` demo's engine: the plant `Runner`, wire codes, the browser Web Worker and the native ticker, after `msre::web`; since 2026-11-25, gh:#1762, also `web::keff` and `web::keff_pool`, the MC page's worker pool running `nee_soon::ebr2_core`'s simplified fresh full core, after `msre::web::{keff, keff_pool}`). Everything but `web` is ungated; `web` is off Android with the link layer it rides on. Not validated; V&V in `docs/ebr2_library.md`. |
| `msre/` | MSRE in one place (gh:#1330): `design` (cited TM-0728 / TM-1070 / TM-1626 constants, re-exporting `nee_soon`'s), `model::MsreModel` (stepping simulator for web demos: circulating kinetics + fuel/graphite feedback + HX, coolant loop, radiator, piping lags; since gh:#1332 fuel- and coolant-pump trips and start-ups), `circulation` (variable-flow circulating kinetics: ~~TM-1070 well-stirred, default, or TM-1626 line model~~ TM-1626 importance-weighted line model, the default since 2026-11-11 (gh:#1330, maintainer: "Let's use ORNL more correct physics"; pinned by `tests/msre_correct_physics_is_default.rs`), or TM-1070 well-stirred, the ablation `MsreConfig::without_line_model`), `pumps` (ORNL-4233 Fig. 23 coast-downs, TM-0728 start-up, `tampines` inertial), `session` (since 2026-11-14, gh:#1570: operator commands, the ideal flux servo, plain-number snapshots, the headless CSV and the T-1 period table for the `msre_web` example; since gh:#1573 also the salt-freeze guard `Session::advance_guarded` / `thaw` and the wall-clock `Pacer` of the self-paced plant worker; no physics of its own), `moltres_drift` (since 2026-11-14, gh:#1575: `outram-park-fork-moltres` is a direct dependency; `line_loss` checks the line model against Moltres's finite-volume precursor drift, and `LoopDrift` steps that drift beside the plant for `msre_web`'s Moltres tab), `web` (since 2026-11-15, gh:#1578, maintainer: "msre code shld reside in library"): the `msre_web` demo's engine (`web::engine`: the plant `Runner`, its messages and wire codes, the browser Web Worker, the native ticker), its k_eff worker (`web::keff`) and the page-side pool and measured split (`web::keff_pool`), moved from the example on `dhoby_ghaut::mc_web` and `bugis::web_demo`; and re-exports `frequency_response`, `first_criticality`, `circulating_kinetics`, `salts`. GUI-free, ~~not target-gated,~~ builds for wasm32; ~~not target-gated~~ **CORRECTED 2026-11-15:** everything but `web` is ungated, and `web` is off Android with the link layer it rides on. Not validated. |
| Layering of the historical-reactor demos (gh:#1735, #1738) | **App:** `dhoby-ghaut` (the high-fidelity workbench binary). **High fidelity:** the `nee_soon` and `dhoby-ghaut` libraries ~~(and `outram-mc-libs` until the gh:#1737 move)~~ (**since 2026-11-25** MSRE N-1 is `nee_soon::msre_n1`, re-exported here as `msre::first_criticality`; the EBR-II driver model is `nee_soon::ebr2_fresh_driver`; the Monte Carlo rungs' models are `nee_soon::mc_rungs`, gh:#1737, #1742). **Web wrapper:** this library, one module per reactor beside its model: `msre::{session, web}` (gh:#1578) and `ebr2::{session, web}` (gh:#1741). The example (`msre_web`, `ebr2_web`) holds only `main`, the app and the drawing. |
| `twin` | The multifidelity digital twin template (epic gh:#1743; core gh:#1744, 2026-11-25). `MultiFidelityTwin<P, M, F>` wires a real-time plant (`PlantModel`, `ControlVolumeMap`, `FeedbackCoupling`) to an optional Monte Carlo case (`MonteCarloCase`) and an optional multiphysics case (`MultiphysicsCase`, enum `MultiphysicsBackend::{GenFoam, Bedok}` at `MeshResolution::{Coarse, Fine}`), with ~~five~~ **seven pages (`TwinPage`, since 2026-11-25, gh:#1756, maintainer: Plant, Graphs, Kinetics (Moltres / burnup / precursors), Freq. (frequency response / surrogate models), Nodes (system-code nodalisation), CFD (coarse mesh), MC (full core); severe accident has no page, atmospheric dispersion is a Plant sub-tab; Kinetics and Freq. are declared by the adopter with `with_view`)**. The coefficient set the plant uses is always named (`CoefficientSource`: cited, committed record, live run); a live Monte Carlo set reaches the plant only on `send_to_plant`. A twin without a model uses `NoMonteCarlo` / `NoMultiphysics` and its page says "not built" with the issue. Headless: `plant_csv`, `dump_cvs`, `coefficient_report`, reached from `headless(args, ...)`. Infrastructure under the "no new physics" rule: its one formula, `reactivity_coefficient`, is the definition (1/k₀ − 1/k₁)/ΔT, pinned equal to `msre::session::coefficient_from_pair`. Tested on a small test plant. Adopters wrap their sessions, bit for bit: `msre::twin::MsreTwin` (gh:#1748: the session, the CV map of TM-1070's lumps and stream points, the N-3 split run natively; multiphysics not built, recorded on gh:#1743) and `ebr2::twin::Ebr2Twin` (gh:#1749: the session, its four nodes and sodium masses, Argonne VARIANT cited; Monte Carlo not built, gh:#1313; `Ebr2Model::set_reactivity_coefficients` added for it). HTR-10 is gh:#1750. `msre_web --dump-cvs/--coefficients` and `ebr2_web --dump-cvs` reach them headless. GUI (gh:#1745): `twin::app::TwinApp` over an adopter's `TwinHost` (~~five tabs on `bugis::tab_bar`, the `bugis::web_demo` panel and zoom buttons, generic Plant trend / CV tables / Monte Carlo / multiphysics pages~~ **since 2026-11-25 (gh:#1756) the app is `twin::shell::TwinShell`, the one UI struct every multifidelity simulator uses (maintainer: "gruvbox, left panel, right panel, central view and bottom panel shld all be in the struct. If something is not available, then grey it out"): Gruvbox, the left panel, a right and a bottom dock per view, the central view with zoom, the seven-page bar with greyed pages (`bugis::tab_bar::tab_bar_greyed`) and the Plant sub-tabs; a simulator fills the slots through `ShellHost`. `TwinApp` is the shell over a `TwinHost`. Adopting it: MSRE gh:#1757, HTR-10 #1758, EBR-II #1759, Fukushima #1760**), and `twin::local::LocalHost`, the native host (plant thread, Monte Carlo and multiphysics each on their own thread, the twin in `Arc<RwLock>`); example `twin_app` (MSRE default, `--ebr2`; `--headless`, `--dump-cvs`, `--coefficients`); phone screenshots in `docs/twin_app_screenshots/` (~~five-page app~~ **the shell, `shell_msre_phone_*`, 2026-11-25**). Not validated. |
| `headless/` | Drives a simulator with no GUI, window or thread (the headless rule below, gh #150). |
| `run_mode`, `trend_log` | The engine's two run modes (`RunMode::Headless` logs, `RunMode::Gui` does not) and the headless mode's live CSV trend log, one row per plant second, on the bugis `CsvLogger` (2026-12-01; `trend_log` is not on `wasm32`). |
| `multifidelity/` | HF → LF model mapping (epic gh:#1177). `double_pipe` (gh:#1178): the double-pipe CFD (`outram-foam-appbuilder-lib`, a normal dependency since 2026-11-03) and the TUAS 1-D exchanger at the same design points, closures read off the CFD, the committed dataset, the rung-3 `evaluate(&x, &θ)`. Since 2026-11-04 (gh:#1194) `double_pipe::fidelity` adapts it to `raffles::fidelity` (`TuasOneD: ParametricModel`, `committed_dataset()` as a `Dataset` with its stored split); `raffles` is a normal dependency for it. Since 2026-11-04 (gh:#1190) `double_pipe::lf_grid` runs the 1-D model at nominal θ on a 375-point grid (committed `lf_grid.csv`) and `double_pipe::cokriging` pairs it with the CFD as a `MultiFidelityDataset` for SMT's MFK. Since 2026-11-04 (gh:#1181) `cokriging::SweepAxes::full_factorial` and `cokriging::sweep` are the design-sweep API (uom-typed axes in, `Prediction`s in order out); the gh:#1182 demo's grid and its MFK artefact go through them. Since 2026-11-04 (gh:#1180) `double_pipe::koh` calibrates θ by Kennedy–O'Hagan (`raffles::fidelity::koh`) on the CFD's training UA, through `one_d::ua` (TUAS's UA without the march, bit-identical to the marched UA). Since 2026-11-04 (gh:#1191) `double_pipe::filtering` tracks a synthetic drifting wall resistance from noisy outlet temperatures with `raffles::filtering`'s FilterPy ports, through `raffles::fidelity::StateSpaceModel` (truth: the CFD's own Nusselt numbers, TUAS conductances via `one_d::ua_with_nusselt`, ε-NTU; synthetic data only). Since 2026-11-04 (gh:#1192) `double_pipe::openda` runs `raffles::openda`'s OpenDA EnKF on the same twin experiment (`FilterKind::OpenDaEnsemble`) and OpenDA's DUD on the CFD training UA beside gh:#1180's KOH posterior (record `verification_and_validation/double_pipe_openda_gh1192.md`). **Infrastructure under the "no new physics" rule:** it builds and runs other crates' models and tabulates their outputs; every correlation and equation it evaluates is TUAS's, the foam crates' or dwsim-libs'. A new closure *model* (a correlation) belongs in the model's crate, not here. |
| `ascii/` | Renders 2-D schematic geometry to a character grid, so a diagram can be checked by a test or an agent. **MOVED 2026-11-02 (gh:#1112)** to `bugis::ascii` (feature `ascii`), re-exported here as `ascii`. |
| `opcua_core/`, `ciet_opcua/`, `htgr_opcua/` | OPC-UA (IEC 62541) server layers for offline demonstration only. Gated off `wasm32`. |
| `bin/` | `ciet_educational_simulator_v2`, `ciet_v2_opcua_client`. |

~~(table listed four modules)~~ **CORRECTED 2026-09-29**: the last five rows
were missing. They were added after checking `src/lib.rs`.

## Crate-specific conventions

- **Scripted edits: python, never perl (HARD RULE, maintainer direction
  2026-09-22).** Perl `s#…#…#` substitutions abort on `#` (`#[test]`,
  `#[derive]`), and `s|…|…|` silently turns `\|` into regex alternation — both
  happened in one session, the second corrupting a doc comment. Use the Edit
  tool, or a `python3` heredoc with exact-string replacement that asserts the
  old text was found. (An ad-hoc editing tool, not a tracked script, so the
  workspace "no Python for docs/accounting" rule does not apply.)
- **Tracer state is application-owned.** Visual components are `egui::Widget`s
  consumed by value and rebuilt every repaint. A `TracerTrain` owned by a
  widget would reset its phase to zero each frame, so the *app* owns the train,
  advances it once per frame, and copies it into the widget at build time. Do
  not "simplify" this by moving the train into the widget.
- **Keep `animation/` `egui`-free** (since 2026-11-02 it is `bugis::animation`; the rule moved with it into `crates/bugis/CLAUDE.md`). Rendering of tracers belongs with each
  visual component (which is already gated off Android), not in `animation/`.
  Adding an `egui` import there breaks the crate's Android build.
- **Enum dispatch, never trait objects.** `PipeVisualState` is the pattern:
  a closed set of state sources matched exhaustively. Same for any future
  multi-source widget.
- **Scalar-backed widgets are not placeholders.** `PipeVisual::from_scalars`
  exists because a `tampines::components::Pipe` needs a whole fluid array
  behind it, which is disproportionate for a schematic connector. Callers pass
  *real* state from their own model. Do not document this path as a stub, and
  do not fabricate values to feed it.

## Examples are offline demonstrations

`RESPONSIBLE_USE.md` binds here directly: the example simulators must never be
connected to live operational systems, plant systems, safety-critical
infrastructure, or restricted infrastructure. When editing example docs, do not
soften the "demonstration model, not a validated model" framing, and do not
describe illustrative plant data (loop geometry, `UA` values, efficiencies,
inventories, controller constants) as though it came from a specific design.

## Human review caught what the tests did not (recorded 2026-08-14)

**This section is evidence, not exhortation.** `RESPONSIBLE_USE.md` says
AI-assisted output is untrusted draft material until a human reviews it. On
2026-08-14 that rule earned its keep twice in one session, on work that
compiled, passed its own tests, and carried V&V doc comments with measured
numbers in them. Both catches came from the maintainer reading the *design*,
not from anything automated.

**1. A second-law violation that no test was looking for.** The helium was
leaving the core hotter than the graphite heating it. It had been visible in
the recorded results of `the_plant_outer_correctors_converge` for some time --
`T_out = 949.7 K` against `T_bed = 896.6 K` -- sitting in a table, in a passing
test, in a doc comment. The assistant had even *reported* the inversion and
moved on, treating "pre-existing" as though it meant "not mine". The maintainer
said it was unacceptable, and it turned out to have three stacked causes: an
arithmetic-mean driving temperature that inverts above NTU = 2, two modules
deriving the same outlet with different `c_p`, and an invented 5 s gas lag.
None of the three would have been found by making the existing tests stricter,
because none of them was testing the invariant at all.

**Follow-up, 2026-09-29 (gh:#391).** Cause (3) was "fixed" on 2026-08-14 by
deriving the lag from the gas holdup and adding a hard second-law clamp on the
remainder. Both were deleted on 2026-09-29: once the bed had its own helium
node (2026-08-17) the lag counted that helium's inertia twice, and the clamp
was a guard standing in for a formulation. The invariant test now passes on
the formulation alone, and the helium circuit outside the bed is two
enthalpy-balance CVs inside a global energy ledger
(`the_whole_plant_conserves_energy_from_fission_to_the_steam_generator`).

*Lesson:* a passing suite is evidence about the properties someone thought to
assert. Physical invariants -- second law, mass conservation, bounded
temperatures -- must be asserted **explicitly**, and noticing a violation is
not the same as fixing it. `the_helium_never_leaves_the_core_hotter_than_the_bed`
(`examples/htgr_sim_v1/physics/mod.rs`) asserts it at every step of its run
(re-checked 2026-09-29, gh:#376 audit: present and passing; worst `T_out -
T_bed` -28.9479 K with no guard anywhere between the bed and the steam
generator). **Scope of the invariant** (maintainer, 2026-09-29): helium
outlet <= bed is a **steady-state** invariant. In a transient that has not
settled, for example an inlet above the bed or a scram, the helium can
legitimately leave hotter than the bed while heating it. Only the sign of the
exchanged heat must agree with the temperature difference at every step. The
test's run starts from the settled seeds and heats nothing from the inlet, so
it holds at every step there.

**2. A control architecture chosen for the wrong reason.** The assistant built
feedforward-plus-PI because that is the common industrial arrangement and reads
as the sophisticated answer. The maintainer asked for **feedback only**. That
is the better choice here and the assistant should have seen why: the
feedforward was an open-loop inverse model of the very exchanger whose duty
depends on the flow it was setting, so it was confidently wrong and the trim
spent its authority undoing it. Removing it improved the settled error from
-0.024 K to +0.000 K.

*Lesson:* "what a real plant usually does" is not the same as "what this model
should do". Prefer the architecture whose assumptions this model can actually
support.

**3. A related instance, same session: `c_p` where an enthalpy inverse
belonged.** The maintainer also pointed out that deriving an outlet temperature
as `T + Q/(m c_p)` is a first-order approximation, exact only for a vanishing
temperature change, and that the energy balance should instead add enthalpy and
invert the EOS for temperature. Measured afterwards: over an HTGR-sized
2 MJ/kg core rise the `c_p` shortcut is **0.733 K** off the exact inverse. That
is small, and it is precisely the class of small inconsistency that produced
cause (2) of the inversion above. `outram_park_fork_coolprop::flash::temperature_hrho`
now provides the exact backward `T(rho, h)`.

**What to do differently.** Before reporting work as done: list the physical
invariants the change could violate and assert them; when an anomaly is
noticed, chase it or say plainly that it is unfixed and why, rather than
filing it as an observation; and when a design has a conventional answer and a
simpler one, say which assumptions each needs and let the human choose.

## V&V documentation

Per the workspace rule, any test that checks physics against a reference must
document **both** methodology and results (measured numbers, the date, the
interpretation) in its `///` doc comment. The existing examples to follow:

- `animation::tests::residence_time_matches_analytical_identity`
- `htgr_sim_v1::physics::temperature_cross::bedok_enthalpy_march::tests::a_crossed_htr10_profile_comes_back_cross_free`
  (**CORRECTED 2026-09-18** — this list previously cited
  `primary_loop::tests::ihx_respects_the_pinch_in_both_directions`, which no
  longer exists: the IHX/pinch logic moved into `steam_generator.rs` on
  2026-08-12 and no equivalent test survived under that name. Verified by
  grep across `examples/htgr_sim_v1/physics/` that the pinch-repair
  methodology+results example now lives in `bedok_enthalpy_march.rs`.)
- `htgr_sim_v1::physics::secondary_loop::tests::saturation_temperature_matches_if97_reference`

**Open verification gaps in `htgr_sim_v1`'s source-term chain** (audit
2026-09-29, `develop` `25270acb`). The ported libraries it drives (TRISO-ATOPS
in `boon-lay`, `changi::puff`, `buangkok::pydoseia`) are verified code-to-code
against their upstreams. The **plant-level coupling** has only
internal-consistency tests. ~~The one comparison against published HTR-10 data is
the passive decay-heat duty (254.0 kW vs Hu's 206 kW, +23.3 %).~~ **Updated
2026-09-29 (merge into `develop`):** published-data comparisons now exist for
the passive decay-heat duty (Hu's 206 kW), Liu & Cao Tables 2 and 3
(`fission_product_release` tests
`the_release_is_compared_uncalibrated_with_liu_cao_tables_2_and_3` and
`circulating_activity_against_liu_and_cao_table_3`, gh:#378/#399), Tables
5/8 → 7/9 through `buangkok` (`crates/buangkok/tests/
liu_cao_external_dose_cross_check.rs`, gh:#379) and TRISO-ATOPS Booth vs CRP-6
Case 1 (gh:#382). All record numbers; none is a validation.
Published data still unused, each with an issue: Liu & Cao Table 5 in the
plant (gh:#377); puff vs plume (gh:#380); `tampines` pebble vs the
GeN-Foam pebble port (gh:#381);
Kugeler 2017 `f_hm` band and the Hu 2006 LOFC curves (gh:#383). Defects that
bias any such comparison, and should be fixed or stated first: gh:#369 (its
`t1/2/t_irr < 0.2` criterion is in the code since gh:#399), #370, #371, #372. **Read these before describing any chain output as verified.**

## Build & test

```bash
cargo build --release -p outram-park-digital-twin-engine
cargo test --release -p outram-park-digital-twin-engine --lib --tests --examples
```

`--examples` matters: the HTGR plant model's tests live in `examples/`, so a
run without it silently skips them.

Android check (library reduces to `animation/`):

> ~~The library reduces to `animation/` on Android and this check passes.~~
> **CORRECTED 2026-09-21**: this check FAILS. Measured with the command
> below: `src/app_scaffold/csv_display.rs:64` and `src/app_scaffold/crash.rs`
> (lines 560, 614, 664) use `egui` without an Android gate, so
> `app_scaffold/` does not reduce away. (Since 2026-11-02 those files are
> `crates/bugis/src/app_scaffold/`, re-exported ungated here, and the line
> numbers are unchanged; gh:#1112. Not re-measured on Android, which would
> need a full engine build for that target.) The failure predates the
> 2026-09-21 widget work: it reproduces with that work stashed. Tracked in
> GitHub issue #239.

```bash
cargo check --release -p outram-park-digital-twin-engine --target aarch64-linux-android
```

## Avoid writing macros (workspace rule, 2026-11-05)

Maintainer direction: macros make code harder to read and review. Do not
write new `macro_rules!` or proc macros in this crate; use functions,
generics, enums and plain `match` arms. Using std and dependency macros
(`vec!`, `format!`, derives) is fine. Full rule: root `CLAUDE.md`, "Avoid
writing macros".

## Transcendentals go through PETIR, never the platform libm (HARD RULE, 2026-11-05)

Maintainer direction (gh:#1290): in this crate, call `exp`, `ln`, `log10`,
`powi`, `powf`, `sin`, `cos`, `atan2` and the rest through
`petir::mathf::RealMath` (`x.r_exp()`, `x.r_ln()`, `x.r_powi(n)`, ...),
never the inherent `f64` methods (`x.exp()`). The inherent methods take
their last bit from the platform's C library (glibc, MSVC, Apple, wasm), so
the same run gives different bits on different machines. PETIR's are one
implementation everywhere. A raw call still compiles and runs, so the
workspace gate `crates/petir/tests/no_platform_libm.rs` is what catches it;
it was red on 2026-11-05 with 40 raw calls in this crate and its sibling
(#1290). Keep it green.
