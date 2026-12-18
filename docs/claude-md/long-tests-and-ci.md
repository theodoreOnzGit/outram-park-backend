<!-- Moved verbatim from the workspace CLAUDE.md on 2026-09-21 (maintainer direction: physics
     rules stay in the root, everything else here behind a pointer). STILL BINDING. -->

### TUAS natural-circulation tests are VERY long running — run them in parallel

**HARD RULE.** The CIET coupled-DRACS natural-circulation regression tests and
simulations in `crates/tuas_boussinesq_solver` (under
`pre_built_components/ciet_nat_circ_tests/`, including
`coupled_dracs_loop_tests/` and `para_heat_loss_regr_tests/`) integrate a
coupled loop at a 0.1 s timestep for 2000–2500 s of simulated time to reach
steady state — see the crate `CLAUDE.md` "Testing Notes".

**They must be run in parallel, not serially.** Let cargo's test harness use
all cores: `cargo test --release -p tuas_boussinesq_solver`. **Do not add
`--test-threads=1`**, and do not wrap them in anything that serialises
execution. If a specific case needs isolation, isolate that case rather than
the whole suite.

- **Budget real wall-clock time.** A default 120 s command timeout will kill
  them mid-run; give them a generous timeout or run them in the background.
- **Run the targeted subset** while iterating (`cargo test --release -p
  tuas_boussinesq_solver <substring>`) and the full suite only when finishing.
- **A timeout is not a failure.** Do not report a killed run as a failing test,
  and never loosen a tolerance because a long test was inconvenient.

### Any test over 5 minutes is gated behind `long-tests` (HARD RULE)

**Every individual test whose runtime exceeds 5 minutes MUST be gated behind
its crate's `long-tests` feature, and that feature MUST be in the crate's
`default` set.** Both halves bind: the gate is mandatory so a fast run is
possible at all, and the default-on is mandatory so the slow tests still run
unless someone deliberately turns them off.

**The threshold is per test, not per suite.** Three tiers — do not collapse
them together:

| runtime | treatment | in a default `cargo test`? |
|---|---|---|
| under 5 min | nothing — a plain `#[test]` | yes |
| 5 min to about an hour | `#[cfg_attr(not(feature = "long-tests"), ignore = "...")]` | **yes**, skipped only under `--no-default-features` |
| multiple hours | plain unconditional `#[ignore = "..."]` | no — opt in with `--ignored` |

**Measure, never inherit a number.** Runtimes in this workspace's own comments
have been wrong by a factor of four (see the rationale doc). Record the number
**with its date**, and re-measure rather than trusting a figure written by a
previous session on different hardware. When it is close to the threshold,
gate it. Do **not** promote an hours-long test into the middle tier, and do
**not** demote a mid-tier test into the bottom one — if a test is the evidence
for a claim quoted in this file, it belongs in the default run.

**A second, orthogonal criterion shares the same flag: a test built on heavy
reference data goes behind `long-tests` even when its runtime is well under 5
minutes** (maintainer direction, 2026-09-20). Cargo gives one lever, not two.
The point is that a *short* run must need no heavy reference data, which is
what makes the CI split below possible. **State which criterion applies in the
`ignore` message and the doc comment** — a reader who sees a 3.3 s test behind
`long-tests` will otherwise assume the runtime figure is wrong.

**This rule is about RUNTIME (and reference data) ONLY. It un-ignores
nothing.** An `#[ignore]` that exists for any other reason keeps it, at any
runtime: measurements and diagnostics that assert nothing, unimplemented or
won't-port work, and anything deliberately on hold by maintainer decision.
Before converting any `#[ignore]` to the feature gate, read its message. If it
does not say the test is slow, leave it alone.

**How to gate one:**

```rust
#[test]
#[cfg_attr(
    not(feature = "long-tests"),
    ignore = "long test (~9 min); runs by default, skipped under --no-default-features"
)]
fn coupled_dracs_loop_reaches_steady_state() { /* ... */ }
```

```toml
[features]
default = ["long-tests"]
long-tests = []
```

**Use `#[cfg_attr(..., ignore)]`, never `#![cfg(feature = ...)]`.** The
`ignore` form keeps the test compiled and reports it as `ignored` when
switched off. Blanking it out with `cfg` makes it disappear silently, and a
test that can silently vanish is a test that rots.

**Turning them off, for iteration only:** `cargo quick-test` (whole workspace)
or `cargo quick-test -p <crate>`. The alias lives in `.cargo/config.toml` and
expands to `cargo test --release --lib --tests --no-default-features`.

**Work is NOT done on a `quick-test` run.** Before reporting work complete,
before committing, and before any hand-off, run
`cargo test --workspace --lib --tests --release`. **Say which of the two you
ran.** "Tests pass (quick-test; long tests not run)" is an honest report.
"Tests pass" after a `quick-test` is not.

**When you write a test that crosses the threshold, gate it in the same
change** — add the feature to the crate's `Cargo.toml` if it has none, and
state the measured runtime in the `ignore` message. Do not guess; measure.

### CI: a compile gate plus a smoke set on `develop`; the full suite on demand

~~CI runs short on `develop` and long on `main`.~~ **CORRECTED 2026-09-29**:
the `main` tier has **never run**. `main` has no `.github/workflows/`
directory, so GitHub never registered `full-tests.yml` (`gh workflow list
--all` lists only `fast tests` and `manual tests`). And the `develop` tier as
it stood (`cargo quick-test` over the affected crates) was measured
impractical: 1 success in 100 runs, 90 min average (GitHub #314). The
maintainer disabled it on 2026-09-29 and chose this design (#414–#417):

| branch | workflow | what runs | `long-tests` |
|---|---|---|---|
| `develop` (push, PR) | `.github/workflows/fast-tests.yml` | **compile gate**: one `cargo test --release --no-run --lib --tests` over the TOP crates from `kovan-cli ci top-crates`, which builds every library once; then the **smoke set** in `ci/smoke-tests.toml` via `kovan-cli ci smoke --run`; on ubuntu, windows and macos | on (default features) |
| `develop` | same file, `known-failures` job | `[[known_failure]]` entries by exact name, **allowed to fail** | — |
| `main` | `.github/workflows/full-tests.yml` | ~~`cargo test --workspace --lib --tests --release`~~ **CHANGED 2026-11-10 (gh:#1337)**: one job per crate, `cargo test -p <crate> --lib --tests --release --no-fail-fast`, via `per-crate-tests.yml` (see "One runner per crate" below), ~~**never registered, never run**~~ **CORRECTED 2026-10-29**: registered 2026-10-21, when the squash merge put `.github/workflows/` on `main` (GitHub's workflow list); ~~its runs not re-checked~~ **CORRECTED 2026-11-10**: its two runs failed (39549698983, 2026-10-21) and were cancelled at the 6-hour job limit (42136324698, 2026-11-06, still inside `outram-mc-libs`) | on |
| `develop` (push, PR) | `.github/workflows/wasm-demos.yml` (added 2026-11-06, gh:#1304) | `scripts/check-wasm-demos.sh`: `cargo check --release --target wasm32-unknown-unknown` of every Pages demo example, the list read from the demos' own `crates/*/web/*/build.sh`; ~2 min warm on a 36-thread machine | — |
| `web-deploy` (push), or `workflow_dispatch` | `.github/workflows/pages.yml` (deploy trigger moved from `develop` 2026-11-06, gh:#1306) | the Pages site in parallel jobs (docs, call graph, demos, assemble; gh:#1305) and, from `web-deploy` only, the deploy. **To deploy: merge or fast-forward `develop` into `web-deploy` and push it** (`git push origin develop:web-deploy`) | — |
| *on request, any branch* | `.github/workflows/manual-tests.yml` | either, chosen by input; one job per crate since 2026-11-10 (gh:#1337), the `crate` input collapsing the matrix to one package | selectable |
| daily, or a push to `ci-kovan/**` | `.github/workflows/kovan-daily.yml` (added 2026-10-11, #834) | kovan's three binaries built and the `--lib --tests` of `kovan`, `kovan-common` and `kovan-web`, on ubuntu, windows and macos; `kovan-web` built for wasm32. ~~**The daily schedule does not start until the file is on `main`.**~~ **CORRECTED 2026-10-29**: the file is on `main` and the schedule runs (scheduled runs 9–11, 2026-10-26 to 28, all failed; not investigated here) | on (default features) |
| daily 00:00 Singapore, or a push to `ci-kovan-nightly/**` | `.github/workflows/kovan-nightly-tests.yml` (added 2026-10-29) | ~~`kovan-cli test` (the full workspace suite)~~ `kovan-cli test --pending-stamps` (only the reaching tests of the stamps pending a workspace test; maintainer, 2026-10-29, #1052) on `develop` (**CHANGED 2026-11-10, gh:#1337**: first `kovan-cli test -p <crate>` for every crate in its own job, each crate's `[test_run]` merged, then the targeted run for what is still pending), its `[targeted_run]` record committed to `develop` by github-actions[bot], ~~then `pages.yml` dispatched~~ (**CHANGED 2026-11-06**, gh:#1306: no dispatch; the record reaches the site with the next merge of `develop` into `web-deploy`), so stamps stop showing "pending workspace test". ~~**Starts on schedule only once the file is on `main`; the push to `develop` needs GitHub Actions on the `develop` ruleset's bypass list.** Runtime on a GitHub runner not yet measured (6 h job cap)~~ **CORRECTED 2026-11-10**: the file is on `main` and the schedule runs (2026-11-06 to 11-10, all green); since 2026-11-05 the record reaches `develop` by a pull request the job merges itself (the workflow header); each targeted run took 5 min and ran no test ("no stamp is pending"). The per-crate jobs are not yet measured | on |

**Checked 2026-10-11:** `gh workflow list --all` reports `fast tests` as
`disabled_manually`, so the two `develop` rows above describe a workflow that
is not running. ~~A push to `develop` starts only `pages`.~~ **CORRECTED 2026-11-06 (gh:#1304, #1306):** `pages` no longer runs on a push to `develop`; it runs on a push to `web-deploy`. `fast tests` still describes a workflow that is not running (not re-checked 2026-11-06).

- **The smoke set is the maintainer's selection** (2026-09-29): Godiva on the
  HIGH tier from the repo's ENDF/B-VIII.0 tapes, Edwards, the outram-foam
  cavity and the Sod shock tube. **That's all.** The tests are **copies**
  hosted in top crates (`tests/ci_smoke/`), so running them reuses the
  libraries the gate built. The originals stay authoritative, and `kovan-cli
  ci smoke` fails if a source goes missing or a host is not a top crate.
- **Adding to it** means a copy in a top crate plus an entry with a `why`. On
  CI, compile time dominates, so a test in a low-level crate is expensive
  there even when it runs in a second.
- **A test left failing on purpose** is marked `#[ignore = "known failing,
  #NNN"]` and listed as a `[[known_failure]]`. Never edit its assertion to go
  green.
- ~~**Nothing on CI runs the long tests** (#293). Whether to add a nightly full
  run on `develop` is open on #417.~~ **CORRECTED 2026-10-29**: the
  maintainer asked for a nightly run on `develop`;
  `kovan-nightly-tests.yml` (row above) is it, not yet run. It runs only
  the pending stamps' reaching tests (#1052), so the long tests are still
  not run on CI as a whole.

`manual-tests.yml` fills that gap: it runs the FULL suite against `develop`
on demand. It has **two** triggers because GitHub exposes
`workflow_dispatch` only for workflows present on the **default branch**, and
~~`main` has no `.github` directory at all~~ (**CORRECTED 2026-10-29**: `main`
has carried `.github/workflows/` since 2026-10-21, so dispatch works too). The second trigger is a push to a
`ci-run/**` branch, which a push event runs from the pushed ref itself:

```bash
git push -f origin develop:ci-run/develop     # full suite, develop's exact tree
```

Force-push is expected — `ci-run/**` branches are disposable triggers, never
merged from, safe to delete. The pattern excludes `develop` and `main` so it
cannot fire on ordinary work.

### One runner per crate for the long tier (gh:#1337, 2026-11-10)

**Maintainer, 2026-11-10: "each crate should have its own runner, it's
running out on 6 hrs".** A GitHub-hosted job is killed at 6 hours, and the
whole-workspace long tier in one job no longer fits (run 42136324698:
compiled 32 min, tested 5 h 28 min, cancelled inside `outram-mc-libs`).
`full-tests.yml`, `manual-tests.yml` and `kovan-nightly-tests.yml` now all
call one reusable workflow, `.github/workflows/per-crate-tests.yml`:

| job | what it does |
|---|---|
| `setup` | `scripts/ci-crate-matrix.sh` turns `cargo metadata`'s workspace members into a JSON matrix; fixes the commit every job tests; in kovan-record mode builds `kovan-cli` once |
| `test` (one per entry) | `cargo test -p <crate> --lib --tests --release --no-fail-fast`, long tests on, `fail-fast: false`, `max-parallel: 16`, 6 h each, cache keyed per crate, a `result-<id>` artifact (status, pass/fail/ignore counts, failing test names, minutes) |
| `summary` | `if: always()`: one table of every entry in the job summary; red if any entry failed, timed out or never reported |

- **The crate list is not written anywhere.** It is the workspace members, so
  a new crate is tested the moment it joins. Nothing is excluded (the
  workflows it replaces ran `--workspace`).
- **A crate that alone is too close to 6 h is split by test target**: one job
  for `--lib` plus one per other target `--tests` would run, generated from
  `cargo metadata`. The opt-in list, with the evidence for each entry, is
  `ci/split-by-target.txt` (2026-11-10: `outram-mc-libs`,
  `outram-park-fork-liggghts`; 198 jobs in all). Splitting is by test
  binary, so it cannot help a crate whose slow tests all sit in `--lib`
  (`tuas_boussinesq_solver`).
- **Feature resolution is per crate.** `cargo test -p X` resolves features for
  X alone, where `--workspace` unified them. A crate that fails only here does
  not build on its own: a defect of the crate, not of CI.
- **Locally:** `scripts/ci-crate-matrix.sh --summary` prints the matrix;
  `--package <crate>` and `--scope fast` narrow it as the workflow does.

**Not yet enabled, deliberately:** `OUTRAM_PARK_REQUIRE_REFERENCE_DATA=1` on
the full job, which turns a data-skip into a hard failure. Whether the whole
workspace passes with it on has **not been measured**; switching it on
unmeasured would paint the job red for the wrong reason. Measure, then enable.

### Jobs GitHub never gives a runner are re-run automatically (2026-12-17)

**Maintainer, 2026-12-17:** "the scripts should take care of GitHub runner
allocation so it don't fail". A job GitHub cannot place (macOS arm64 capacity,
run 50017595686: cancelled after 15 minutes with runner id 0, no steps and the
annotation "was not acquired by Runner") fails its run without any test
failing. `.github/workflows/rerun-unallocated-jobs.yml` watches the test
workflows; when one fails, `scripts/rerun-unallocated-jobs.sh` re-runs it only
if a job was never placed, waits, and repeats up to attempt 3. Real test
failures and runs cancelled as a whole are never retried on their own. A
`workflow_run` workflow runs only from the default branch, so it acts once it
is on `main`; by hand: `DRY_RUN=1 scripts/rerun-unallocated-jobs.sh <run id>`
reports what it would do.

### Core crates on five platforms, on every push to `develop` (2026-12-17)

**Maintainer, 2026-12-17:** "Make petir and openfoam basic lib tests run on 5
platform CI for fast tests on develop. These must always pass", then "All
should have no fail fast flag. Pls include njoy and farrer park tests too".
`.github/workflows/core-crates.yml` runs the full suites (default features,
`--no-fail-fast`) of `petir`, `outram-foam-basic-lib`, ~~`njoy-outram-park-fork`~~
and `farrer-park` on x86-64 Linux, aarch64 Linux, macOS, Windows and an
Android x86-64 emulator (`scripts/android-crate-tests.sh`). **CHANGED
2026-12-18** (maintainer: "Let's not put the njoy tests then in fast
tests"): njoy is not in it; its suite took 45 min and needs the ACE
submodule. It is a workflow
of its own because `fast tests` has been disabled in the repository settings
since 2026-09-29. A pin that holds on one platform only is ignored elsewhere
by name, with the reason in its `#[cfg_attr(..., ignore = "...")]`.
