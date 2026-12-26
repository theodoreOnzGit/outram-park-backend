# CLAUDE.md

Guidance for Claude Code (and other AI assistants) working in this repository.

**How this file is organised (2026-09-21).** Rules about getting the
**physics** right come first and are written out in full. Everything else is a
one-line pointer to `docs/claude-md/`. **A pointer does not make a rule
optional**: when the task touches that topic, read the file, because it binds
exactly as if it were here.

| When you are… | Read |
|---|---|
| using `kovan-cli`, handling literature (the maintainer supplies the corpus), or digitising a figure | [`docs/claude-md/kovan-tooling.md`](docs/claude-md/kovan-tooling.md) |
| running an agent fleet or a `Workflow` (post progress every 15 min) | [`docs/claude-md/agent-fleet-reporting.md`](docs/claude-md/agent-fleet-reporting.md) |
| committing (token trailers) or merging `develop` → `main` (historian report) | [`docs/claude-md/accounting-and-historian.md`](docs/claude-md/accounting-and-historian.md) |
| writing or editing any `README.md` or markdown with math | [`docs/claude-md/markdown-format.md`](docs/claude-md/markdown-format.md) |
| adding or changing a public API; judging a crate's maturity; the Haiku API test | [`docs/claude-md/api-design-and-maturity.md`](docs/claude-md/api-design-and-maturity.md) |
| asked for a "bookkeeping pass"; ~~regenerating `docs/<crate>-api.md`~~ (mirrors retired 2026-12-15, gh:#2120); tempted to write Python for docs/accounting | [`docs/claude-md/bookkeeping-and-api-docs.md`](docs/claude-md/bookkeeping-and-api-docs.md) |
| writing Rust (enums not `dyn`, no `Box`, no lifetimes, `Arc<RwLock>`, explicit `match` on `Result`) | [`docs/claude-md/rust-design-rules.md`](docs/claude-md/rust-design-rules.md) |
| looking up a crate, or changing a dependency (`burn`, BLAS, versions) | [`docs/claude-md/members-and-dependencies.md`](docs/claude-md/members-and-dependencies.md); one version of every dependency is a HARD RULE in [`AGENTS.md`](AGENTS.md#one-version-of-every-dependency-workspace-wide-hard-rule) (2026-12-17) |
| adding a dependency, test or example (Android/Termux, wasm), or a deep file path (170-char cap) | [`docs/claude-md/portability-android-wasm-paths.md`](docs/claude-md/portability-android-wasm-paths.md) |
| writing a slow test, or touching CI (`long-tests` tiers, TUAS parallel runs) | [`docs/claude-md/long-tests-and-ci.md`](docs/claude-md/long-tests-and-ci.md) |
| building an egui simulator (headless mode is mandatory) | [`crates/outram-park-digital-twin-engine/CLAUDE.md`](crates/outram-park-digital-twin-engine/CLAUDE.md) |
| preparing anything for **human review** (the bottleneck): every practice that makes it cheaper, including building the picture before the code is read | [`docs/claude-md/human-review.md`](docs/claude-md/human-review.md) |
| writing a tutorial, deep dive or interactive demo (**mobile-first is a HARD RULE**) | [`docs/claude-md/mobile-first-tutorials-and-demos.md`](docs/claude-md/mobile-first-tutorials-and-demos.md) |
| designing or writing any lesson, tutorial or deep dive (question chain, rung ladder, Code Review map links (code walks removed 2026-10-14), honest numbers) | [`docs/lessons/lesson-philosophy.md`](docs/lessons/lesson-philosophy.md) |
| asked to enable the working-hours guardrail (opt-in, off by default) | [`docs/claude-md/working-hours-guardrail.md`](docs/claude-md/working-hours-guardrail.md) |
| asked for Singlish mode | [`docs/claude-md/singlish-mode.md`](docs/claude-md/singlish-mode.md) |
| publishing, upgrading dependencies, or needing consolidation history | [`docs/workspace-maintenance.md`](docs/workspace-maintenance.md) |
| wanting the reasoning and worked examples behind a rule | [`docs/claude-md-rationale/`](docs/claude-md-rationale/) |

Each member crate has its own agent instructions and, where relevant, a
`docs/` folder. **The crate's own instructions are the authority for that
crate.** Since 2026-11-05 (maintainer: "every crate should use this
structure") they live in the crate's **`AGENTS.md`**, which binds every
agent, Claude included; the crate's `CLAUDE.md` is a short pointer whose
`@AGENTS.md` line imports it. **Edit a crate's rules in its `AGENTS.md`,
never in its `CLAUDE.md`.** A link elsewhere to `crates/<crate>/CLAUDE.md`
still reaches the rules through that pointer.

## Scope boundary: this file governs `outram-park-backend` ONLY — never a parent folder (HARD RULE)

**This file, and every crate-level `CLAUDE.md` under `crates/*/`, apply
exclusively to the `outram-park-backend` repository tree** — this directory and
everything under it, nothing else. This repo is sometimes checked out *inside*
another person's project — as a git submodule, a subtree, or a plain nested
clone. When that is the case, **none** of these rules apply to the **parent**
project, its other submodules, or its top-level files. Ever. This binds
regardless of which directory the session's working directory happens to be in.

**How to tell whether a given file or command is in scope.** Resolve its
repository root and compare it against *this* repo's own root:

```bash
git -C <path-in-question> rev-parse --show-toplevel
```

If that root is `outram-park-backend` itself (or, for a submodule mount, the
path where this repo is checked out), the rules here apply. If it resolves to a
**different** root, **this file has no authority there**, full stop, no matter
how the session got there or what was discussed earlier in the conversation.

**Concretely, when a parent project merely contains this repo as a
submodule/subrepo:**

- Only apply this file's rules to work actually inside this repo's own working
  tree. A commit, build, dependency change, or doc edit anywhere else in the
  parent project is governed by *that* project's conventions — not by anything
  written here.
- Do not assume the parent project uses `kovan`, GitHub issues, this repo's git
  hooks, or any other tool mandated here. Do not install or run them against
  the parent's own tree on the strength of this file.
- If a task spans both, this file governs only the parts touching this repo's
  own tree. If it's unclear which rule set a change falls under, **ask rather
  than guessing outward.**
- This applies even mid-session: if the working directory moves out into the
  parent (or a sibling), re-check scope before continuing. Nothing here
  "sticks" once you've left this repo's tree.

**Why this exists.** `CLAUDE.md` guidance is easy to over-apply once read into
a session — the failure mode is carrying a rule outward onto unrelated code
that merely happens to live in the same checkout. The boundary is this
repository's own root, determined by its own `.git`, not the process's current
working directory and not how far back the rule was stated.

# Part 1 — Physics and correctness (read every session)

## Get the PROCESS right first; the answer comes second (HARD RULE)

**Maintainer direction, 2026-09-18.** This is the governing rule of how work is
done in this workspace, and every other rule below is downstream of it.

**Never reason backwards from a target number.** Fix the inputs, the physics,
the instrument and the assumptions on their own merits — from literature, from
upstream, from first principles — and then report whatever answer that
produces. A right answer obtained by a wrong process is worth **less than
nothing**, because it looks like evidence while carrying none: it cannot fail,
so it cannot inform, and the next person inherits a number with no provenance.

### What this forbids

- **Tuning an input until a comparison passes.** The benchmark is the check;
  the moment it becomes an input, the check is gone.
- **Moving a threshold to make a test pass.** If a gate fails, the first
  hypothesis is that the *thing being gated* is wrong, not the gate.
- **Choosing the instrument after seeing the result.** Pick the measure the
  physics calls for, state why, and keep it even when it is unflattering.
- **Quietly repairing a number you already published.** Correct it in place,
  say what it was, say what changed it.

### What it requires

1. **Justify every input from outside the comparison.** A material property
   comes from the literature or from the upstream code, with a citation —
   never from what makes the answer come out right.
2. **Fix the protocol, not the criterion.** When a bound is breached, change
   the procedure until it is genuinely satisfied.
3. **Match the instrument to the physics**, and say why it is the right one.
4. **Test the assumption the result rests on**, especially when it is
   load-bearing and convenient. An assumption that has never been able to fail
   is not evidence.
5. **Report the disagreement when there is one.** An honestly-derived miss is
   worth more than a fitted hit.
6. **Say which numbers to quote** when several exist, and why the others do
   not count.

**Worked example.** The HTR-10 filling fraction (GitHub issue #216) was missed
by −8.7 % and closed to **−0.9 %** — and the process is why the result is
worth anything: `µ` was ablated across the *literature* graphite range rather
than tuned, all four cells reported including the two that miss by 3–6 %; a
breached quasi-static bound was fixed by lengthening the settle window 4×
rather than relaxing the threshold; a rate-independence control was run and
**revised two of my own numbers**, halving one and exposing another as an
artefact. And the rule cuts the other way: questioning whether a run was
reproducible — an assumption no test had ever challenged — exposed a P0 defect
in which the HTR-10 bed gave a *different answer every run*, because the
neighbour grid iterated a randomly-seeded `HashMap`.

> **The point is not that 0.61 was reached. It is that the run which reached it
> was capable of missing.**

## Model hierarchy: correct physics first, surrogates uncalibrated before calibrated (HARD RULE)

**Maintainer direction, 2026-09-17.** This governs *what kind of model* to
reach for, and in what order. It applies to every crate in this workspace.

**Exception, `raffles` (maintainer direction, 2026-10-12):** calibration is acceptable when it is the intention — surrogates calibrate by definition; see [`crates/raffles/AGENTS.md`](crates/raffles/AGENTS.md).

### High-fidelity crates: the correct physical model is the top priority

**Implement the governing physics. Nothing outranks it** — not ergonomics, not
runtime, not a number that matches a reference. Where a high-fidelity crate
cannot yet carry the real model, say so plainly rather than substituting
something cheaper that reads as if it does.

### Correct physics is the DEFAULT SETTING, not an opt-in (HARD RULE)

**Maintainer direction, 2026-09-20. Binds every high-fidelity crate**, i.e.
every crate whose job is to represent physics rather than to tabulate,
orchestrate or visualise it — `outram-mc-libs`, `njoy-outram-park-fork`,
`outram-foam-*`, `farrer-park`, `tampines*`, `bedok`, `boon-lay`,
`outram-park-fork-*`, `changi`, `nee_soon`.

**Physics the evaluation, the correlation or the governing equation SUPPLIES
must be applied unless a caller explicitly ablates it.** A physics term behind
an off-by-default flag is, in practice, physics the code does not have: nobody
passes the flag, the examples do not pass it, and the recorded V&V numbers are
measured without it.

**Concretely:**

- **Default ON.** If the data carries it and the model is meant to represent
  it, the constructor applies it. Do not put it behind a flag "for
  performance" and do not make the *caller* responsible for knowing it exists.
- **Ablation must be an explicit, visible act** — a `without_*` builder or a
  named environment knob, never the default state. An ablation that is the
  default is not an ablation, it is a missing term.
- **Runtime is not a reason to default it off.** Correctness outranks runtime
  (see the section above). Where the cost is large, state it in the doc
  comment with a measured number.
- **Pin the default with a test.** A default that nothing asserts will drift
  back off silently. `crates/outram-mc-libs/tests/correct_physics_is_default.rs`
  is the pattern: construct through the ordinary path and assert the physics is
  present.
- **When a default changes, RE-MEASURE every V&V number that depended on it**,
  and record the movement including when it is unflattering.

**Why this is a rule and not a preference — the case that produced it.** On
2026-09-20 a nine-hypothesis hunt for `outram-mc-libs`' ICSBEP residuals found
that **unresolved-resonance self-shielding (URR) and resonance elastic
scattering (DBRC) both defaulted OFF**, and that *no* ICSBEP benchmark example
enabled them. Every recorded residual for Godiva, Jemima, HST-009 and LCT-008
had been measured against a model missing both. The omission was invisible
because a missing physics term does not announce itself in `k_eff` — it just
shifts it.

Worse, the defaults were *mis-read* during the hunt itself: a grep for
`with_urr_probability_tables` returned hits in `lct008_keff.rs` and that was
taken as the feature being ACTIVE, when three lines away it read
`urr: args.iter().any(|a| a == "--urr")` — off unless asked for. **Counting a
symbol's presence is not checking a default.**

**And the fix made the benchmark numbers WORSE, which is the point.** Turning
URR on moved Jemima from `-253` to `-395 pcm`; DBRC+URR moved LCT-008 from
`+165` to `+139` (a shift not resolved at 0.7 sigma). Correct physics is not
selected by whether it flatters a comparison — the same lesson as gh:#192's
two-body cap, which moved Godiva **+85 pcm away** from its experiment and was
kept because it was right.

### Low-fidelity crates: hierarchical surrogates, in this order

**A hierarchical (physics-derived, reduced-order) surrogate is preferred to a
data-driven one, and preferred to a calibrated one.** A model whose structure
comes from the physics degrades gracefully outside the range it was built in;
a fit does not, and a fit *looks* right precisely where it was fitted.

The order is mandatory:

1. **Build the hierarchical surrogate and run it UNCALIBRATED.** Derive every
   coefficient from geometry, material properties and the governing equation.
   Then compare against data and **record the disagreement**. This is the step
   that is usually skipped, and it is the only one that produces evidence: an
   honestly-derived 14 % error is worth more than an exact match obtained by
   tuning, because only the first one was capable of failing.
2. **Only then calibrate**, against data, and validate. State which parameters
   were adjusted, over what range, against which dataset, and what the
   uncalibrated value was.
3. **Calibration must be accompanied by ABLATION TESTING.** Turn each
   calibrated parameter off — or back to its derived value — one at a time,
   and report how much of the agreement it was carrying. A calibration whose
   contribution has not been measured is indistinguishable from curve-fitting,
   and the ablation is what tells a reader which parts of the model are
   physics and which are fitting.

**Never calibrate a free parameter until a comparison passes.** That converts
the reference into an input and destroys the check. If a derived model
disagrees, the finding is the disagreement — investigate the geometry, the
material data, or whether the reference describes the same quantity at all.

**Worked example, 2026-09-17** — `htgr_sim_v1`'s HTR-10 passive decay-heat
path. The original two-leg chain had its conductance split *fitted* so the
series value reproduced Hu et al.'s published 206 kW, and carried **no
radiation term on either leg**. Rebuilt as five legs derived from the R-Z zone
map, published vessel dimensions, ZBS `k_eff(T)` and Stefan-Boltzmann on the
two radiative legs, it gives **234.5 kW — +13.9 % against the published
figure, derived and not fitted**. Calibrating an effective axial length until
it matched exactly was considered and rejected by the maintainer. ~~The +13.9 %
is now a real gate that can fail~~ **CORRECTED 2026-11-03:** the gated value
~~has been **254.0 kW, +23.3 %** since 2026-09-28~~ was 254.0 kW, +23.3 %
from 2026-09-28, after later changes to the chain; **CORRECTED 2026-12-01
(gh:#208):** ~~**236.0 kW, +14.6 %**~~ 236.0 kW, +14.6 % since the reflector was resolved into
radial rings, measured by the normal suite; **CORRECTED 2026-12-01 (gh:#2034):**
**226.0 kW, +9.7 %** since the bed-to-wall leg takes the Kirchhoff mean of the
bed conductivity (its sign predicted before the change, its size not). The lesson is unchanged: it is a real gate that can fail; the previous
exact agreement could not. Also note that Hu et al.'s 206 kW is an input to
their pre-test analysis, cited from an unpublished 2003 INET report, not a
measurement. See `crates/outram-park-digital-twin-engine/CLAUDE.md`.

## Debugging a port: read upstream first (HARD RULE)

**When a ported module misbehaves, find out how the upstream code handles that
exact situation BEFORE proposing, writing, or testing a fix.** Most of this
workspace is a translation — NJOY2016, PFLOTRAN, CoolProp, GeN-Foam, OFFBEAT,
`code_aster`, DWSIM, GSL, LIGGGHTS, FLEXPART — and in a translation the
overwhelmingly likely cause of a discrepancy is that upstream does something
the port does not. **Upstream is the specification.** Reasoning about the
physics from first principles, or from what the port's own comments claim, is
not a substitute for reading it.

1. **Find the upstream routine** that owns the behaviour and read it — the
   Fortran/C++/VB source, not just the manual. Vendored sources live in the
   gitignored `vendor/` folders; the manuals are in `kovan`'s literature store.
2. **Ask what upstream does that we do not.** Bounds and guards are the usual
   answer: an upper energy limit, a card default, a branch on a format flag, a
   range check, a special case for a boundary. **A missing *limit* is a far
   more common port defect than a wrong *formula***, because formulas get
   reviewed line-by-line during translation and control flow does not.
3. **Check the data's own format flags before blaming the code.** ENDF-6 (and
   equivalents elsewhere) change the meaning of a section based on flags —
   `LSSF`, `LRU`/`LRF`, `LI`, `INT`. A "missing physics" hypothesis that
   ignores the flag will send you porting a module you did not need.
4. **Only then form a hypothesis, and state its predicted sign and magnitude
   before you measure.** If the fix would move the answer the wrong way, you
   have the wrong hypothesis — stop and go back to step 1.

**Record what you find in the issue**, including when upstream turns out to
handle it the same way we do — that result is worth as much as a defect, and
saves the next session repeating the search.

**Why this exists.** The U-238 ring-RPT discrepancy was recorded with "URR
self-shielding not reconstructed" as the leading hypothesis. Reading the
evaluation first would have shown `LSSF=1` in U-238's `LRU=2` range — MF=3
already carries the infinitely-dilute unresolved cross sections, so the
reconstruction is *not* low, and adding PURR self-shielding would have moved
the case **further** from the reference. Hours went into a first-principles
argument and two speculative patches that reading `broadr.f90` and the ENDF
flag would have pre-empted.

**A second-order consequence, worth knowing.** Because neither code broadens
above `thnmax`, a shared-grid comparison against NJOY at 293.6 K that does
*not* split at the limit measures only the **unbroadened** table — on all
three uranium nuclides, **zero** shared grid points fall below it. ~~This port's
Doppler broadening is therefore **not verified against NJOY at all**, despite
a 293.6 K comparison that reads as ~1e-6 agreement.~~ **CORRECTED 2026-10-05**
— that shared-grid comparison verified nothing about broadening, and the lesson
stands, but broadening itself has since been verified by other instruments:
grid-independent band integrals below `thnmax` agree to ~~3.5–6.7e-4 on U-234,
U-235 and U-238, inside `errthn = 1e-3` (2026-09-20, gated by
`tests/acer_broadening_vs_njoy2016.rs`)~~ **7.8e-12 on U-235** (re-run
2026-10-06, gh:#616; the 3.5–6.7e-4 figures were the 2026-09-20 record on
U-234/235/238, and only U-235 is gated by
`tests/acer_broadening_vs_njoy2016.rs`, at `errthn = 1e-3`), and BROADR at
293.6 K reproduces NJOY2016's own PENDFs word for word on ~~7~~ **8** nuclides
(2026-09-26, `tests/pendf_stages_vs_njoy2016.rs`: five light LRP=0 nuclides,
Si-30, Cl-35, Ar-37; corrected 2026-10-06, gh:#616). See
`crates/njoy-outram-park-fork/verification_and_validation/acer_ce_vs_njoy2016_multi_nuclide.md`.

> Full original text of all four sections, with the complete worked-example
> tables and the `thnmax` correction history:
> [`docs/claude-md-rationale/process-and-porting-lessons.md`](docs/claude-md-rationale/process-and-porting-lessons.md).

## Verification & validation documentation (mandatory)

**Whenever verification and validation (V&V) are concerned, the documentation
must contain both the methodology and the results of the test.** This is a hard
rule for anything that checks physics against a reference — benchmark comparisons,
cross-section reconstruction gates, convergence studies, fidelity comparisons.

Concretely, the doc comment (or `docs/` entry) for a V&V test must state:

- **Methodology** — what is being computed, the reference/benchmark it is judged
  against, the inputs (geometry, material, data source, tolerances), and the pass
  criterion.
- **Results** — the actual measured numbers *with uncertainty* (e.g. `k_eff =
  1.12451 ± 0.00202`, `+12451 pcm` from benchmark), the date/data-version they
  were taken on, and the interpretation (what the result implies about the model).

A V&V test whose documentation states only what it does, but not what it produced,
is incomplete. Record results where a reader meets the test: in the `///` doc
comment of the test/example itself, and — for iterative studies worth citing in a
paper — in the relevant `docs/` development-history entry.

### Code-to-code: round-off-level differences are acceptable below 1e-8 relative

**Maintainer judgment, 2026-10-20.** When a port is compared against its upstream
(or two routes are compared), **bit-identity is the goal, but a round-off-level
difference — e.g. 1 ulp from a different `libm`, a vectorised `exp`, or a changed
operation order — is acceptable when the relative difference is below ~~1e-8~~
**1e-9** (CORRECTED 2026-11-17, maintainer: "1e-9 supercedes").** Comparisons
already accepted between 1e-9 and 1e-8 **stay accepted**, flagged (maintainer:
"those which need 1e-8 and are accepted shld be acceptable"); they are listed
on gh:#1614. A new one needs 1e-9.

- **Bit-identical is still strongly preferred** (maintainer, same day): it is a
  yes/no check that automation can judge alone. **The moment a residual appears,
  a human has to judge it**, and review time is the scarcest resource here (see
  "Human review is the bottleneck"). So do the work to reach bit-identity first —
  match the operation order, the `libm`, the FMA use — and use this allowance only
  where that is genuinely out of reach, saying why.
- **Still report it, and flag it for the maintainer.** State the count
  bit-identical, the worst difference and its cause; "acceptable" means it does
  not block a merge, not that it goes unrecorded or unreviewed.
- **Explain the cause.** An unexplained difference is a finding to investigate,
  whatever its size; this allowance is for differences whose round-off origin is
  understood.
- **It does not relax physics V&V gates** (benchmark residuals, pcm, experimental
  tolerances), nor a bit-identity pin a test already holds — moving such a pin
  still needs the reasons the "PROCESS right first" section demands.
- **Moving a pin for rounding (maintainer, 2026-11-17):** "Pins can move if they
  r due to rounding errors, is ok. 1e-9 for most errors, 1e-4 for propagated
  error." A pin may be re-pinned when its value moved by round-off: up to
  **1e-9 relative** for a direct difference, and up to **1e-4 relative** for a
  *propagated* one (a last-bit change carried forward, e.g. a Monte Carlo
  random walk diverging after one rounded collision). Record the old and new
  values and the relative change where the pin lives. A move beyond those
  bounds, or one with an unexplained cause, still needs the reasons above.
  First use: gh:#1613 (Godiva k-trace, 4.6e-6 propagated). ~~Not reconciled
  yet with the 1e-8 code-to-code allowance above~~ Reconciled 2026-11-17: 1e-9
  supersedes 1e-8 there too.


### No regression pins until there is concrete V&V at unit-test level (HARD RULE)

**Maintainer, 2026-11-26.** No pin on a model's own output until the pieces
it depends on have concrete V&V at the unit-test level. The full rule, with
what it does and does not cover, is in [`AGENTS.md`](AGENTS.md#no-regression-pins-until-there-is-concrete-vv-at-unit-test-level-hard-rule)
(moved there the same day, maintainer: "Move to agents md pls").

### Tests that must not regress (HARD RULE)

**Maintainer, 2026-12-14.** Behaviour a maintainer or contributor has fixed
and asked to stay fixed is pinned by named tests, listed in the crate's
`AGENTS.md` under "Behaviour that must not regress". A failing one means the
change is wrong: never edit, loosen, ignore or delete it. Full rule in
[`AGENTS.md`](AGENTS.md#tests-that-must-not-regress-hard-rule).

## Search the workspace before building anything (HARD RULE)

**Before attempting a solution — and before briefing an agent on one — scan
this workspace for existing code that solves the problem, or comes close to
solving it. Always reuse.** Writing something this workspace already contains
wastes time and tokens, and worse, creates a second implementation that
silently drifts from the first.

This is a **hard rule, not a preference**, and it applies to *specifying* work
as much as to writing it. A brief that names an approach without first
checking what exists is the same defect one level up: the agent follows it
competently and produces a duplicate.

**Why it needs to be a rule.** This workspace is ~~48~~ ~~**49** (bugis added 2026-11-02)~~ ~~**50** (punggol added 2026-11-20)~~ ~~**51** (kembangan added 2026-11-22)~~ ~~**52** (kovan-core added 2026-12-15)~~ ~~**53** (kovan-notes added 2026-12-15)~~ **54** (kovan-review added 2026-12-15) crates, many of them ports
of mature codes. The prior is **"this probably exists already"**, not "this
needs writing". On 2026-08-12 alone, five separate pieces of work were
specified before checking, and **every one turned out to be already present** —
packed-bed friction and effective conductivity, an implicit heat-exchanger
solver, the FV operators a brief proposed building on, an `inletOutlet`
boundary condition, and a bounded-scalar limiter. A whole subsystem
(`crates/tampines/src/pebble_bed/`, 5,656 lines, 34 passing tests) was found
only by a documentation audit, having had no consumer and gone unnoticed while
related work was being written elsewhere.

**How to comply, concretely.** Before writing or briefing:

1. **Grep for the domain noun, not your intended API name.** You are looking
   for someone else's vocabulary, not your own.
2. **Read the relevant crate's `CLAUDE.md` and `docs/`.** Several crates
   document capabilities that are not obvious from their names, and several
   document *deliberate* omissions you would otherwise "fix" wrongly.
3. **Check `src/` of the crate you are editing, not only the `examples/` you
   are working in.**
4. **Search sibling crates for the same lineage.** Ports often exist in pairs;
   a defect or a feature in one usually has a counterpart in the other.
5. **State in the brief what you checked**, so the agent can correct you. "I
   searched X and Y and found nothing" is falsifiable; silence is not.

**Reuse in preference to porting, and porting in preference to writing.** If
direct reuse does not compose, port the *logic* and **cite the reference
implementation in the doc comment** so the two cannot drift unnoticed. Only
write something new when both fail, and say plainly in your report why.

**A checked-and-rejected is a good answer.** "I looked at X and it does not
cover this because …" is valuable and should be reported. What is not
acceptable is not looking.

Related: [`docs/human-corrections-to-ai-work.md`](docs/human-corrections-to-ai-work.md).

## A doc claim contradicted by the code is a DEFECT — fix it in the same change (HARD RULE)

**When you find a statement in any `docs/`, `CLAUDE.md`, `README.md` or `///`
doc comment that the code contradicts, correct it in the change where you
found it. Do not file it, do not "note it for later", and do not report it as
an observation while leaving it in place.** A stale doc is not a tidiness
problem; it is a false statement that the next reader — human or agent — will
act on.

**Why this is a hard rule and not a courtesy.** This workspace's docs are the
primary interface to ~~48~~ ~~**49** (bugis added 2026-11-02)~~ ~~**50** (punggol added 2026-11-20)~~ ~~**51** (kembangan added 2026-11-22)~~ ~~**52** (kovan-core added 2026-12-15)~~ ~~**53** (kovan-notes added 2026-12-15)~~ **54** (kovan-review added 2026-12-15) crates that no one can hold in their head, and the
search-before-building rule above *depends on them being true*. A stale
"missing" claim is the worst kind, because it causes exactly the duplication
this file exists to prevent: an agent reads "no model exists", believes it,
and writes a second one. Three were found in a single session on 2026-09-17 —
including one claiming `reference-data/endf/` held only a README when it holds
**39 ENDF/B-VIII.0 tapes**. That claim carried an explicit **re-verification
stamp** (*"re-verified 2026-08-12 — still true"*) and was still wrong. A dated
"still true" marker is evidence of when someone last looked, not that the
claim holds now — **re-check the claim, never trust the stamp.**

**How to comply:**

- **Correct it where it lives**~~, including the generated
  `docs/<crate>-api.md` mirror if the source doc comment changed
  (`kovan-cli api-docs <crate>`)~~. **RETIRED 2026-12-15** (maintainer, gh:#2120): the generated
  Markdown API mirrors and `kovan-cli api-docs` are gone; rustdoc
  (`cargo doc --release -p <crate> --no-deps`) and kovan's code map read
  the doc comments directly, so the comment is the only copy to fix.
- **Strike through rather than delete** when the claim shaped a decision —
  `~~old claim~~ **CORRECTED <date>** — new position`. The history is why a
  reader can trust the correction; a silent edit looks like the doc was always
  right.
- **Say what you verified**, not just what is now true. "39 tapes present" is
  checkable; "this is fixed" is not.
- **A claim you cannot check is not a claim you may leave standing unmarked.**
  Mark it `Not re-checked` with the reason.
- **This binds for docs you did not write and were not asked to touch.**
  Finding it makes it yours. The one exception is the scope boundary at the
  top of this file: a doc whose repository root is not this one is out of
  scope entirely.

**This does not license rewriting docs you merely disagree with.** The trigger
is a claim the *code contradicts* — a falsifiable mismatch you have checked,
not a wording preference. Fixing style while claiming to fix staleness is how
a review pass becomes an unreviewable diff.

## Human review is the bottleneck: make it cheap

**Maintainer direction, 2026-10-05.** AI output stays untrusted until a human
reviews it, and AI produces work far faster than one maintainer can review it.
So **review time is the scarcest resource in this workspace.** Before handing
anything to the maintainer, prepare it the way
[`docs/claude-md/human-review.md`](docs/claude-md/human-review.md) lists. That
file is the index of every practice that spends less review time per finding:
the picture before the code
([`visual-review-first.md`](docs/claude-md/visual-review-first.md)), drawn
geometry, V&V docs with results, predictions written before runs, inline code
walks, struck-through corrections, the Bookkeeping status axes, and the
human-corrections log. When a new review practice is adopted, add a row there.

# Part 2 — Compliance and workflow

## Responsible use & data policy (mandatory, NUS compliance)

This repository is governed by five root-level compliance documents — read
them in full before doing substantive work if you have not already; the
summary below is not a substitute. They exist so the project stays compliant
as an NUS-affiliated open-source effort, and they bind AI assistants
specifically, not just human contributors:

- **`RESPONSIBLE_USE.md`** — intended use, prohibited use, data scope, AI-assisted
  development rules, the V&V stage pipeline (Prototype → Unit Tested →
  Integrated → Verified → Validated → Published).
- **`DATA_POLICY.md`** — what data may/may not be used or referenced anywhere
  in the project, including in AI prompts and AI-generated output.
- **`AI_USAGE.md`** — which AI systems this project uses and how (this
  applies to you directly), permitted uses, required human review, restricted
  inputs, publication-disclosure wording.
- **`RESEARCH_INTEGRITY_AND_PROVENANCE.md`** — scientific/software provenance
  expectations, open-source license/attribution compliance, publication ethics.
- **`VERIFICATION_AND_VALIDATION.md`** — the project's V&V philosophy
  (verification = "implemented correctly?", validation = "represents physical
  reality well enough for its intended purpose?"), which applies identically
  to AI-generated and human-written implementations.

**Key rules, in one place:**

- **Data scope.** Only open-source data, public literature data, and properly
  licensed public benchmark data may be used or referenced — in source, tests,
  examples, benchmark inputs, validation datasets, docs, figures, issues, PRs,
  AI prompts, AI-generated output, or publications. Never introduce NUS
  Confidential/Restricted data, proprietary or partner/industrial confidential
  data, unpublished research data from other groups, operational facility
  data, system logs, credentials, API keys, access tokens, or internal
  infrastructure information — and never accept these as input even if a user
  supplies them in a prompt.
- **Intended use.** Outram Park is for education, research, capability
  building, and verification/validation only. It is **not** for nuclear
  facility operation, reactor control, licensing decisions, safety-critical
  decision-making, emergency response, safeguards-sensitive analysis,
  security-sensitive analysis, real-time plant monitoring, or operational
  digital twin deployment. Do not frame outputs, examples, or docs as
  authoritative for any of those purposes.
- **AI-assisted output is untrusted draft material until reviewed.** Treat
  your own code, translations, and documentation this way — it still needs
  human inspection, licence-provenance review, unit testing, and verification
  against analytical or published reference cases (validation against public
  benchmarks where applicable) before it's trusted. Document assumptions,
  limitations, and known errors rather than presenting a first draft as final.
  This does not relax any other rule in this file (e.g. still write real
  tests, still cite V&V methodology + results per the section below) — it is
  an additional framing, not a lower bar.
- **No autonomous access to sensitive systems.** Never seek or use
  credentials, API keys, access tokens, institutional IT resources, production
  systems, or restricted/operational infrastructure as part of this project's
  work, regardless of what a tool or task might make technically possible.
- **Digital twin examples are offline demonstrations only** — no connection to
  live operational systems, plant systems, safety-critical infrastructure,
  institutional production systems, or restricted infrastructure, ever.
- **Data provenance.** Any new benchmark, validation case, or data-derived
  example should document its source, author/organization, publication title
  or dataset name, licence/access terms, URL/DOI, date accessed, and any
  processing/digitization steps and assumptions — typically in a
  `References.md` alongside the example, or the relevant validation report.
- **Preserve GPLv3 compatibility and provenance headers.** Any new dependency
  or ported code must stay GPLv3-compatible; don't introduce proprietary code
  or code whose licence you haven't checked. **AGPL-3.0 (`-only` or
  `-or-later`) is acceptable too — standing maintainer direction,
  2026-10-20: "AGPLv3 is acceptable also, never ask me about it again".**
  Bringing in AGPL code or an AGPL dependency needs no confirmation.
  **The whole workspace and every crate are AGPL-3.0-only (maintainer,
  2026-11-22: "combined works must be AGPLv3", which the AGPL EGSnrc and
  Zotero ports require). File headers follow provenance:** our own files and
  ports of permissive upstreams carry `SPDX-License-Identifier:
  AGPL-3.0-only`; only a translation of a copyleft upstream keeps that
  upstream's GPL/LGPL line, with its attribution. Record:
  `docs/relicensing-agpl-2026-10-20.md`, addendum 2026-11-22. Do
  record it: the crate's `license` field and `NOTICE` say AGPL, and its row in
  `docs/claude-md/members-and-dependencies.md` says so. Keep the attribution header
  block (upstream project, source file, version/commit, copyright, licence)
  on any file that ports from an upstream project — don't strip it during
  refactors, and don't remove or water down `RESPONSIBLE_USE.md`/
  `DATA_POLICY.md`/the other compliance docs' content while editing them.
- **Don't fabricate or overclaim.** Never report a validation result that
  wasn't actually produced by running the check, and never describe
  not-yet-verified functionality as done/working.

## Workflow rules (mandatory)

- **Never auto-commit or auto-push.** Do not run `git commit` or `git push`
  unless the user explicitly asks — **or the stop hook asks for it.**
  - **The stop hook counts as that explicit ask.** When
    `~/.claude/stop-hook-git-check.sh` reports uncommitted changes and asks you
    to commit and push, that is the maintainer's own configured automation
    granting authorisation. Commit and push without stopping to re-confirm.
  - **That authorisation covers feature branches and `develop` only. Never
    `main`.** No hook, and no inference from one, authorises a push to `main`;
    pushing there always needs the maintainer to ask for it in so many words.
  - The hook authorises *pushing*, nothing else. It does not authorise opening
    a pull request, merging, force-pushing, or bumping versions — those still
    need an explicit request.
  - **`develop` requires a pull request, but the founder may bypass it**
    (maintainer, 2026-10-22). Check which account is logged in with
    `gh api user --jq .login`: as `theodoreOnzGit` (or another always-bypass
    actor listed in [`AGENTS.md`](AGENTS.md)), push to `develop` directly;
    GitHub's "Bypassed rule violations … must be made through a pull request"
    is an expected notice, not an error — **do not report it or ask about
    it**. Any other account opens a pull request instead.
- **Never auto-bump versions** in `Cargo.toml` files. Only bump versions when
  explicitly requested.
- **Always build and test in release mode.** Use `--release` for all `cargo`
  invocations — see "EVERYTHING is release" under "Build & test". Never run
  tests or builds in debug mode.
- **Use rust-analyzer (the LSP tool) for all code-intelligence workflows.**
  For any symbol query — a definition, every reference/caller, type/hover
  info, or listing symbols in a file or across the workspace — reach for the
  rust-analyzer LSP tool first, **not** text search (`grep`). It resolves
  symbols semantically, so it does not confuse a module path with a like-named
  identifier the way a text match can.
  - **The LSP tool here is read-only** — `goToDefinition`, `findReferences`,
    `hover`, `documentSymbol`, `workspaceSymbol`, and call hierarchy. It does
    **not** expose rename / code-action / `applyEdit`.
  - For a refactor an editor would drive with *rename*, first use
    `findReferences` to enumerate the sites, then apply the edits yourself,
    and rely on the compiler as the reference checker — every missed reference
    is a hard error pointing at the exact line. Prefer this over a blind `sed`
    rename, which can silently mangle a colliding name.

## Issue tracking — GitHub issues (mandatory)

Track all tasks and roadmap progress in GitHub issues on
`theodoreOnzGit/outram-park-backend`, via `gh`, not TodoWrite or markdown
TODO lists.

```bash
gh issue list --state open                       # what is open
gh issue view <number>                           # details + comments
gh issue create --title "..." --body "..."       # file one
gh issue comment <number> --body "..."           # progress
```

- **Do not close issues on your own initiative.** Propose the closure with
  its evidence; the maintainer decides.
- **Labels:** `bug`, `enhancement`, `epic`, `P0`…`P3`. One epic per member
  crate; state blocking relationships in the body in words ("blocked by #123").
- **After a plan is approved, convert it into issues before writing code** —
  one child issue per deliverable, under the relevant crate's epic.
- **Roadmap / progress questions** are answered from `gh issue list/view`.
- **If `gh` is unavailable**, fall back to the harness task tools and say so
  in the hand-off.
- **`op-*` ids are historical** references into the retired issue tracker; do not
  look them up in `gh` and do not mint new ones.
- The tracker holds *work to do*; the per-project `memory/` files hold
  *durable facts and preferences*. Both stay in use.

## Build & test

**Toolchain: Rust 1.99.1** (maintainer direction, 2026-10-20: "make 1.99 the
standard"), pinned in the root `rust-toolchain.toml`, so rustup selects it for
every cargo command in the repo. The Pages build stays on its own pinned 1.98.0
(`RUSTUP_TOOLCHAIN` in `.github/workflows/pages.yml`, gh:#772) until that pin is
bumped deliberately. Historical records keep the toolchain they were run with.

> Measured evidence, the CI-trigger investigation and the long-tests worked
> examples: [`docs/claude-md-rationale/build-test-and-ci.md`](docs/claude-md-rationale/build-test-and-ci.md).

A system BLAS is **only** needed to run `outram-foam-basic-lib`'s
`matrix_bench` test (its sole remaining `ndarray-linalg` dev-dependency) — no
library in the workspace needs it (`sudo pacman -S openblas` /
`sudo apt install libopenblas-dev`).

~~**This workspace has two submodules**~~ ~~**This workspace has three
submodules** (CORRECTED 2026-11-27)~~ ~~**This workspace has five submodules**~~ ~~**This workspace has seven
submodules**~~ ~~**This workspace has eight
submodules**~~ **This workspace has nine submodules** (CHANGED 2026-12-26,
maintainer: `crates/hdf5-outram-park-utilities`, from
`theodoreOnzGit/hdf5-pure-rust`, add-ons to `hdf5-pure` for OpenMC HDF5 files;
excluded from the workspace until a crate depends on it, gh:#2234).
~~eight~~ (CHANGED 2026-12-22, maintainer: the OpenMC tutorial notebooks
too: `upstream/openmc-notebooks`, `openmc-dev/openmc-notebooks`, **no licence
file**, so run or read them from the submodule and do not copy them into this
tree; shallow). ~~seven~~ (CHANGED 2026-12-22, maintainer: the ICSBEP model repositories
go under `upstream/` too): `upstream/mit-crpg-benchmarks`
(`mit-crpg/benchmarks`, MIT licence, OpenMC models of ICSBEP cases) and
`upstream/openmc-validation` (`openmc-dev/validation`, **no licence file**:
run its scripts from the submodule, do not copy them into this tree), both
shallow and both pointing at the original repositories, not forks; plus the
five below (CHANGED 2026-12-20, maintainer: the OpenMC and OpenFOAM ESI forks go "under
the upstream folder"): `upstream/openmc` (`theodoreOnzGit/openmc`, `main` =
OpenMC v0.16.0 `617d35a` plus one commit `09ab3a9` with the container-built
`openmc` and `libopenmc.so`, the code-to-code reference for `outram-mc-libs`) and
`upstream/openfoam-esi-fork` (`theodoreOnzGit/openfoam-esi-fork`, the v2506
reference for the `outram-foam-*` crates), both shallow; plus the three below — `reference-data/ace`
(`theodoreOnzGit/ace_and_other_data`, since 2026-09-20), holding the gzipped
NJOY2016 ACE tables that are too large to track here directly,
`crates/kovan-literature/reactor-literature` (`theodoreOnzGit/reactor-literature`,
since 2026-09-22), holding the open literature PDFs (see "Literature and the
Kovan corpus" below), and
`crates/outram-foam-appbuilder-lib/verification_and_validation/genfoam_vs_upstream_gh1361/refs`
(the `genfoam-vs-upstream-refs` branch of `theodoreOnzGit/C-_YouTube_OpenFoam`,
since 2026-11-27, maintainer decision), holding the GeN-Foam
differential-test references (`*.ref.txt.gz`, ~78 MB); new references are
written there and committed in that repository. Clone with `git clone --recurse-submodules`, or run
`git submodule update --init` afterwards. A plain clone leaves each path an
**empty directory rather than an error**, so nothing complains until something
looks for a file and does not find one. (Since 2026-09-30 the first workspace
`kovan-cli` command fetches the literature submodule if it is empty; the ACE
submodule is still yours to fetch.) **Since 2026-10-15, `.githooks/` keeps
initialised submodules in step:** after `git pull` (merge or rebase) or a
branch switch, `submodule-sync.sh` checks each one out at the recorded commit,
skipping any with uncommitted work ~~and never initialising one~~. **CHANGED
2026-12-18** (maintainer): it also initialises and fetches any submodule not
yet initialised, so a pull brings ~~all three~~ all ~~five~~ ~~seven~~ eight in (the two `upstream/` forks are large: shallow, but a full source tree each);
`git config opb.submoduleInit false` turns that off in one clone. It needs
`git config core.hooksPath .githooks` (which `scripts/install-token-hooks.sh`
sets).

```bash
cargo build --workspace --release                   # all libraries
cargo check --release --workspace --lib --tests     # type-check
cargo test  --workspace --lib --tests --release     # run the test suites
```

Note: a bare `cargo test --workspace` also compiles the **examples**. Use
`--lib --tests` to skip them.

### EVERYTHING is release — every profile, every target, no exceptions

**Maintainer direction, 2026-09-19: "everything should be release, no debug".**
**Every `cargo build`, `check`, `test`, `run`, `clippy` and `bench` in this
workspace passes `--release`** — in a command you type, in a command a doc
tells someone to type, and in a script. This includes `cargo check`, which
otherwise builds a second complete `target/debug` tree beside the release one,
and it includes every `--target` cross-compilation invocation (the wasm and
Android gates), which default to the dev profile and put the result under a
directory nobody looks at.

The profile changes what a check *costs*, never what it *reports*. Measured
2026-09-19: moving the gates to release took the five build trees from ~15 GB
to 5.2 GB for identical results. `cargo install`, `cargo publish` and
`cargo fmt` need nothing — the first two build in release already, the third
builds nothing.

**Release runs with integer overflow checks ON** (GitHub #761, maintainer
approval 2026-10-07): an integer overflow panics instead of wrapping silently.
Measured cost: +8.3 % on NJOY RECONR+BROADR, +2.7 % on Edwards, under 1 % on
the CFD smoke target and on MC transport, with identical results. Code that
wraps on purpose (LCG/PCG state, hashes) must use `wrapping_*` or
`Wrapping<T>`; any other overflow panic is a bug to fix, never to silence.
Table and protocol: the `[profile.release]` comment in the root `Cargo.toml`.

**Historical records stay as they were run**
(`verification_and_validation/generated/`, `debug_markdowns/`, ~~the
`docs/<crate>-api.md` mirrors~~ (retired and removed 2026-12-15, gh:#2120;
git history keeps them), the V&V logs). Fix the instruction, never the
receipt.

### Every function an agent writes or changes is reached by a test (HARD RULE)

**Maintainer direction, 2026-10-07 (gh #740, #768).** When an agent writes or
changes a function, at least one test must reach it **in the same change**.
"Reach" means through the call graph: a test of a caller counts, so this does
not call for a trivial unit test per function.

- **Exceptions:** GUI drawing code and `main`/CLI glue, where a test is
  impractical. Each needs a one-line reason in its doc comment, like a panic
  justification.
- **Why:** kovan flags a function no test reaches as *needs improvement*, and
  a reviewer re-confirming a caller after its callee changes needs passing
  reaching tests as evidence. Agents add functions far faster than tests get
  backfilled.
- **Checking:** `kovan-cli review untested` (gh #768, not built yet) will list
  violations. Until then the rule is checked by the author.

### Slow tests and CI (summary)

- A test over **5 minutes** (or one needing heavy reference data) is gated
  behind the crate's `long-tests` feature, which is **on by default**.
  Multi-hour tests use a plain `#[ignore]`.
- **Tests never race for the same file (HARD RULE, 2026-11-27):** a test
  that writes, deletes or changes a file uses its own copy at a unique path
  (`tempfile`), never a fixed shared name; full rule in
  [`AGENTS.md`](AGENTS.md).
- `cargo quick-test` skips them, for iteration only. **Work is not done on a
  quick-test run**: before reporting complete, run
  `cargo test --workspace --lib --tests --release`, and say which one you ran.
- TUAS natural-circulation tests are very long: run them in parallel, never
  `--test-threads=1`, and a timeout is not a failure.
- ~~CI runs quick on `develop` and full on `main`.~~ **CORRECTED
  2026-09-29**: the `main` tier has never run. CI on `develop` is a compile
  gate over the top crates plus a four-case smoke set
  (`ci/smoke-tests.toml`: Godiva HIGH tier, Edwards, cavity, Sod). The full
  suite runs only on demand (`manual-tests.yml`).

Full rules, tiers and CI triggers: [`docs/claude-md/long-tests-and-ci.md`](docs/claude-md/long-tests-and-ci.md).

## Rust design rules (mandatory) — short form

- **No trait objects** (`Box<dyn …>`, `&dyn …`, `Arc<dyn …>`): dispatch with
  enums. Traits remain as compile-time contracts on each concrete type.
  Where an upstream API forces one, contain it in our own wrapper
  ([`AGENTS.md`](AGENTS.md#contain-an-upstream-api-our-design-rules-forbid-hard-rule),
  2026-12-22).
- **No `Box<T>`** (recursive structures excepted): own by value or `Arc<T>`.
- **No lifetime parameters** on structs, traits or impls: own, `Arc`, or index.
- **Shared mutable simulation state is `Arc<RwLock<T>>`**, read-only data is
  `Arc<T>`; no channels for simulation state.
- **`uom` everywhere** a physical quantity crosses an API, with named type
  aliases for complex quantities.
- **`no_std` maps are `hashbrown`**, through each crate's `crate::hash`
  module; never a `BTreeMap as HashMap` stand-in (maintainer, 2026-11-16).
- **Handle every `Result` with an explicit `match`**, never `?`, `unwrap` or
  `expect`, in all new agent-written code; a panicking `Err` arm states why
  (maintainer, 2026-11-26).

Full text, with the enum-dispatch pattern: [`docs/claude-md/rust-design-rules.md`](docs/claude-md/rust-design-rules.md).

## Kovan-reviewed functions are closed to modification (HARD RULE)

**Maintainer direction, 2026-11-05:** "for functions kovan reviewed, apply O
from SOLID as far as possible. open to extension, closed to modification.
Cos i don't want to review them again. Refactoring should only be done if
confirmed by human maintainer/founder/reviewer."

**A function carrying a human review stamp in kovan is not edited**: not its
body, signature, doc comment or behaviour, and not by a refactor, rename,
reformat, macro removal or "small cleanup". Any change voids the stamp and
puts it back in the maintainer's review queue, the scarcest resource here
("Human review is the bottleneck").

- **Extend instead.** Add a new function, a new type, a wrapper that calls the
  reviewed one, a new module, or a `with_*` / `without_*` builder beside it.
  New behaviour lives in new, unreviewed code that calls the reviewed code
  unchanged.
- **Design new code so it extends without edits.** Note that adding a variant
  to a reviewed enum forces edits to every reviewed `match` on it: prefer a
  new type or a new function over a new variant there. Where an edit to
  reviewed code is genuinely unavoidable, that is the case below.
- **Modifying a reviewed function needs explicit confirmation first,** from a
  human maintainer, founder or reviewer, for that change. Ask before editing,
  say which reviewed functions it touches and why extension does not work,
  and record the confirmation in the GitHub issue. This includes fixing a
  defect: report it and ask; do not patch it silently. Agents never decide
  this alone, and a general instruction ("refactor X", "remove the macros",
  #1253) does not count as confirmation for the reviewed functions inside it.
- **How to tell whether a function is reviewed:** its folder's `review.md`
  holds a `kind = "review"` block whose `target` is the function's `fn:` id
  (the id is in the same folder's `kovan.toml`); kovan's Code Review shows the
  same state. Check before editing any function, not only the ones you
  expect to be reviewed.
- **Unreviewed code** is outside this rule, but still change it as little as
  the task needs.

## Avoid writing macros (workspace rule, 2026-11-05)

**Maintainer direction, 2026-11-05:** "the use of macros makes code more
difficult to read/review ... avoid use of macros". Do not write new
`macro_rules!` or proc macros in this workspace. Write functions, generics,
enums and plain `match` arms instead, even when that repeats a few lines:
a reviewer reads them as written, rust-analyzer resolves them, and kovan's
call graph and stamps see every function. A macro hides its expansion from
all three.

- **Using** macros from std and dependencies (`vec!`, `format!`, `assert!`,
  `#[derive(..)]`, `#[test]`, serde's derives) is fine; this rule is about
  writing them.
- ~~**Existing macros** (32 files across 16 crates on 2026-11-05) are not
  mass-refactored. Replace one with plain code when you change the code
  around it, and never inside a kovan-reviewed function without the
  confirmation the rule above requires. `monte_carlo_web`'s `rung_table!` is the first candidate.~~
  **CHANGED 2026-11-05 (maintainer: "refactor out the custom macros for me
  workspace wide"):** every hand-written `macro_rules!` was replaced with
  plain code that day (#1253), behaviour unchanged, including inside the
  reviewed `outram_mc_libs::physics::transport_csg::transport_history_vr`
  (confirmed by the maintainer for that refactor). ~~One is left:
  `raffles`' exported `quantities!`, used by
  `outram-park-digital-twin-engine`; its removal is a public API change
  awaiting the maintainer (#1253).~~ **CORRECTED 2026-11-27:** two are left:
  `raffles`' exported `quantities!`, used by
  `outram-park-digital-twin-engine`, and `kovan-codegen`'s exported
  `kovan_fixed_point!` (`src/macros_support.rs:160`, the crate's
  declarative-macro example; the copy at `:63` is template text inside a
  string). Removing either is a public API change awaiting the maintainer
  (#1253). Verified by `grep -rn "macro_rules!" crates`. Text inside string literals and doc
  comments (`kovan-codegen`'s generated output) is not a macro here.
- **If a macro seems unavoidable**, ask the maintainer first and say why
  plain code does not work.

## Never declare modules through a macro (HARD RULE)

**Maintainer direction, 2026-11-04.** Every `mod` in this workspace is a
plain `mod name;` (or `mod name { … }`) line in source, never generated by a
`macro_rules!` (`mod $m;`), a proc macro or `include!`. A macro may still
generate enums, dispatch and impls over modules that are declared plainly.

- **Why.** kovan builds its code tree by reading `mod` lines from the source
  text (`crates/kovan-common/src/call_graph/modules.rs`); it does not expand
  macros. A module declared by a macro has no `kovan.toml`, no functions in
  the review and no stamps: it is invisible to review. Found 2026-11-04,
  when the HTR-10 web demo and nine other `monte_carlo_web` rungs were
  missing from kovan because `rung_table!` declared them.
- **Pinned by** `crates/kovan/tests/no_macro_declared_modules.rs`, which scans
  every `.rs` file in the workspace and fails on a `mod $…` in a macro.

## GUI rendering is wgpu only, never glow (HARD RULE)

**Maintainer direction, 2026-10-27: "refactor glow out completely, just use
WGPU in all crates at all times … this will be a hard rule for this
workspace".** Every crate, every target, native and browser:

- **No crate asks for glow**: no `features = ["glow"]` on `eframe` (or
  anything else), no direct `glow` dependency, no `eframe::Renderer::Glow`.
  Web demos set `renderer: eframe::Renderer::Wgpu`.
- **Browser fallback is wgpu's own.** The `glow` crate stays in `Cargo.lock`
  on wasm32 under `wgpu-hal`: that is how wgpu drives WebGL2 where a browser
  has no WebGPU. It is not a crate here choosing glow; leave it.
- **Pinned by** `crates/outram-park-digital-twin-engine/tests/wgpu_only_renderer.rs`,
  which scans every `Cargo.toml` and `.rs` file and fails on a violation.

## Portability — three hard build rules (summary)

- **Every non-GUI library must compile on Android/Termux**
  (`aarch64-linux-android`), checked with `--all-targets`. Android-hostile
  dependencies, tests and examples are gated off in the *same* change.
- **In-scope crates must compile for `wasm32-unknown-unknown`**
  (`scripts/check-wasm.sh`). That is compilation only; never call a crate
  wasm-ready on the strength of it.
- **No new file path over 170 characters** (repo-relative).

Full rules, gating patterns and exclusions: [`docs/claude-md/portability-android-wasm-paths.md`](docs/claude-md/portability-android-wasm-paths.md).

## Tutorials and demos work on mobile and never lag (HARD RULES) — short form

**Maintainer direction, 2026-10-04.** Every tutorial page and interactive demo
must work on a phone. Each demo has a full-page **main view** with on-screen
**zoom in, zoom out and reset** (centre and fit) buttons, plus a
**collapsible side panel** that holds every control, folded by default on a
narrow screen. Gestures may supplement the buttons, never replace them. Check at
phone width before calling it done.

**No lagging (HARD RULE, 2026-10-04):** the app never freezes. The UI thread
only draws and handles input; every calculation longer than a frame (data
processing, transport, sweeps, loading) runs in a background worker or thread
and streams results, with progress shown. Check that panning, zooming and
sliders stay responsive during the heaviest computation.

Full rule, layout sketch and reference implementation: [`docs/claude-md/mobile-first-tutorials-and-demos.md`](docs/claude-md/mobile-first-tutorials-and-demos.md).

# Part 3 — The workspace

## What this is

**OUTRAM PARK backend** — the Cargo **workspace** that houses the OUTRAM PARK
(Open-source Unified TRAnsient Multi-Physics Advanced Reactor simulation Kit)
Rust suite.
Several crates that used to live as independent GitHub repositories under
`github.com/theodoreOnzGit` are now consolidated here under `crates/` and are
built, tested, and published from this single repository.

~~**47 member crates**~~ ~~**48 member crates** (`kovan-web` added 2026-10-06).~~ ~~**49 member crates** (bugis added 2026-11-02).~~ ~~**50 member crates** (`punggol` added 2026-11-20, gh:#1391/#976).~~ ~~**51 member crates** (`kembangan` added 2026-11-22, gh:#1699).~~ ~~**52 member crates** (`kovan-core` added 2026-12-15, gh:#2119).~~ ~~**53 member crates** (`kovan-notes` added 2026-12-15, gh:#2098).~~ **54 member crates** (`kovan-review` added 2026-12-15, gh:#2098). ~~All GPL-3.0 except the whole kovan family (`kovan`, `kovan-web`, and since 2026-10-07 `kovan-common`, `kovan-literature`, `kovan-discovery`, `kovan-semantics`, `kovan-metrics`, `kovan-codegen`) and, since 2026-10-05, `dhoby-ghaut`, which depends on `kovan` (all AGPL-3.0-only).~~ **CORRECTED 2026-10-20 (gh:#973, maintainer direction): 43 of the 48 are now `AGPL-3.0-only`**, and the root `[workspace.package]` default is too. ~~**Five are HELD at `GPL-3.0-only` by an explicit `license` field** until their third-party authors' consent is recorded on gh:#973 — `bedok`, `raffles`, `tampines`, `tampines-steam-tables`, `tuas_boussinesq_solver`. **Most FILES still carry a GPL-3.0 SPDX header and must keep it**: a translation of a copyleft upstream (OpenFOAM, GSL, cfMesh, DWSIM, FLEXPART, Blender, RustBCA, PFLOTRAN, MOOSE/PRISMS, Moltres, the Octave control package) cannot be relicensed, so 18 crates — PETIR among them — convey as **AGPL combined works under GPLv3 §13 / AGPLv3 §13** and ship `LICENSE.GPL-3.0` beside `LICENSE`. The per-crate record, with the published versions each crate grandfathers, is [`docs/relicensing-agpl-2026-10-20.md`](docs/relicensing-agpl-2026-10-20.md).~~ **CORRECTED AGAIN 2026-10-20 (maintainer: "All crates AGPLv3"): all 48 are `AGPL-3.0-only`**; `tuas_boussinesq_solver`, `tampines` and `tampines-steam-tables` convey as combined works with `LICENSE.GPL-3.0`. Record: `docs/relicensing-agpl-2026-10-20.md`. The roster,
maturity marks, internal dependency edges and the dependency policy (all
versions in the root `[workspace.dependencies]`) are in
[`docs/claude-md/members-and-dependencies.md`](docs/claude-md/members-and-dependencies.md).
Two things to know without opening it: **all nuclear-data code belongs in
`njoy-outram-park-fork`** (transport crates are data-free), and **a crate's own
`CLAUDE.md` is the authority for its status**, never a roster row.

### Adding a member crate: a README is mandatory (HARD RULE)

**Maintainer direction, 2026-09-28.** A new member crate, placeholder or not,
lands with a `README.md` in the **same change**, and never without one. The
README states:

- the crate's **name and its backronym**, spelled out letter by letter, under
  the MRT-station naming convention (`docs/ecosystem-naming.md`);
- its **scope**, and the one question it answers;
- its **status**, stated plainly (a placeholder says "nothing is implemented");
- the **research, education and V&V only** banner from `RESPONSIBLE_USE.md`;
- the **Bookkeeping status** table (both axes unchecked).

**A new crate is `no_std` + `alloc` with a default `std` feature (HARD
RULE, maintainer direction 2026-11-22: "All new crates shld follow this
pattern from now on").** `#![cfg_attr(not(any(feature = "std", test)),
no_std)]` and `extern crate alloc;` at the root, `default = ["std"]`, every
workspace dependency taken with its `std` forwarded from the crate's `std`
feature, and the crate added to `scripts/check-nostd.sh` in the same change.
`kembangan` and `punggol` are the pattern.

The same change also adds the crate's own `AGENTS.md` (its rules) and the
standard `CLAUDE.md` pointer importing it (copy any crate's), the member line in the
root `Cargo.toml`, its row in
[`docs/claude-md/members-and-dependencies.md`](docs/claude-md/members-and-dependencies.md),
its row in `docs/ecosystem-naming.md` when it is a named domain, and updates
every member **count** in this file. `crates/bishan/` is the placeholder
pattern: `Cargo.toml`, `src/lib.rs` with a `SCOPE` constant and one test,
`README.md`, `AGENTS.md` and the `CLAUDE.md` pointer.

## Literature and the Kovan corpus (brief)

- **The maintainer supplies the kovan corpus** and ingests literature
  manually. Do not ingest literature into kovan on your own initiative.
- **From time to time the maintainer may ask you to hardcode the mind map, the
  standard corpus and annotations in `kovan-literature`.** Do it when asked.
- Open literature lives in the `reactor-literature` submodule at
  `crates/kovan-literature/reactor-literature/`; proprietary literature is in
  the maintainer's private repository, never here. Details:
  [`crates/kovan-literature/CLAUDE.md`](crates/kovan-literature/CLAUDE.md).

## Session completion

This protocol applies when ending an implementation workflow. It is
subordinate to explicit user, repository, and orchestrator instructions.

1. **File issues for remaining work** — `gh issue create` for anything that
   needs follow-up.
2. **Run quality gates** (if code changed) — tests, linters, builds, in
   release mode, and say which suite you ran (see "Build & test").
3. **Update issue status** — comment progress on in-progress items; propose
   closures rather than making them.
4. **Handle git by the never-auto-commit/push rule** — report `git status` and
   the proposed commands and wait for approval, unless the user or the stop
   hook has asked for the commit.
5. **Hand off** — summarise changes, validation, issue status, and any blocked
   commit/push step with the exact command and error.
