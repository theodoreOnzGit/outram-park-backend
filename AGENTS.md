# Agent Instructions

This project tracks work in **GitHub issues** on
`theodoreOnzGit/outram-park-backend`, using the `gh` CLI. The workspace rules
are in [`CLAUDE.md`](CLAUDE.md) and they bind every agent, not only Claude.
This file is a short pointer for agents that read `AGENTS.md` first.

## Quick Reference

```bash
gh issue list --state open                       # what is open
gh issue view <number>                           # details + comments
gh issue create --title "..." --body "..."       # file one
gh issue comment <number> --body "..."           # progress
```

## Rules

- **One version of every dependency, workspace wide (HARD RULE, maintainer 2026-12-17):** versions live only in the root `[workspace.dependencies]`; members inherit with `workspace = true`. Full rule below.
- **Every GUI uses BUGIS (HARD RULE, maintainer 2026-12-16):** colours, type scale, controls and egui come from `bugis` (`bugis::Theme`, `bugis::style`, `bugis::egui`), never a literal font size or a local theme; the style guide is in [`crates/bugis/AGENTS.md`](crates/bugis/AGENTS.md) and every GUI crate's `AGENTS.md` points to it.
- Use `gh` issues for ALL task and roadmap tracking. Do not use TodoWrite,
  TaskCreate or markdown TODO lists.
- **Do not close issues on your own initiative.** Propose the closure with its
  evidence; the maintainer decides.
- **Labels:** `bug`, `enhancement`, `epic`, `P0`…`P3`. There is one epic per
  member crate. GitHub has no dependency graph, so state blocking relationships
  in the issue body in words ("blocked by #123").
- **After a plan is approved, convert it into issues before writing code**:
  one child issue per deliverable, under the relevant crate's epic.
- **`op-*` ids are historical** references into the retired issue tracker. Do not
  look them up in `gh` and do not mint new ones.
- **If `gh` is unavailable**, fall back to the harness's task tools and say so
  in the hand-off.
- The tracker holds *work to do*. Durable facts and preferences go in the
  per-project `memory/` files and `MEMORY.md`.
- **Lockstep crates.io releases: tests green before each publish** (maintainer,
  2026-10-21, gh:#971). When publishing to crates.io in lockstep, every
  crate's tests must be green before that crate is published. Low-level crates
  are tested and published first, concurrently with the tests of the
  higher-level crates still running, so the publish queue starts early and
  crates.io's rate limits are spread over the run instead of hitting at the
  end. Ideally a script drives this (`scripts/release-lockstep.sh`); the agent
  manages it.
- **No dependency cycles between workspace crates, ever: check before merging
  to `develop`** (maintainer, 2026-11-05). `cargo publish` resolves normal,
  dev and optional dependencies that carry a version against crates.io, so
  every internal edge of any kind must form a DAG. A cycle blocks the lockstep
  release, and it was found only at release time for v0.0.4.
  - **Check before every merge to `develop`:**
    `bash scripts/release-lockstep.sh --dry-run`. It reads `cargo metadata`
    and stops at "dry run: stopping before tests". If it says "dependency
    cycle", fix the cycle before merging, and delete the `release/` output it
    writes.
  - **The directions are fixed:**
    - `bugis` (GUI art and theme) is standalone: no workspace crate except
      `petir`.
    - `nee_soon` depends on `tampines`, never the reverse.
    - `outram-park-digital-twin-engine` depends on `dhoby-ghaut`, never the
      reverse.
  - **Fix a cycle by moving the code, not by hiding the edge.** An example or
    a test that needs a higher-level crate moves to that crate. For example, a
    web demo that uses the engine deploys from the engine, and widget logic
    that calls physics crates lives in the engine while its art stays in
    `bugis`.
- **HARD RULE: a merge to `develop` must compile natively AND for wasm**
  (maintainer, 2026-11-05). Before merging or pushing to `develop`, run both
  gates in release mode and merge only when both are clean:
  - **Native:** `cargo check --release --workspace --lib --tests`.
  - **Wasm:** `bash scripts/check-wasm.sh`, the `wasm32-unknown-unknown`
    gate over the in-scope crates.
  - **Pages demos (since 2026-11-06, gh:#1304):** `bash scripts/check-wasm-demos.sh`,
    a `wasm32-unknown-unknown` check of every Pages demo example, which
    `check-wasm.sh` (`--lib` only) cannot see. CI runs it as
    `.github/workflows/wasm-demos.yml` on push to `develop` and on pull requests.

  **Why:** develop 16240d670 compiled natively but broke the Pages site
  build. `kovan-common`'s founder ballots (`review/signing/founders.rs`,
  #1248) used `chrono`, which `Cargo.toml` listed only for native targets,
  so the wasm build stopped at "unresolved import `chrono`". A native check
  cannot see a target-gated dependency. Compiling is the bar here, not
  running: a wasm compile does not make a crate wasm-ready (root
  `CLAUDE.md`, Portability).
- **HARD RULE: with several parallel streams in one session, run the full
  integration test ONCE, at the end, before pushing** (maintainer,
  2026-11-26: "if working on multiple parallel streams and many changes in
  the same session, pls only run the final integration test at the end
  before pushing").
  - **While the streams are in flight**, each one runs only the checks for
    what it touched: the tests of the changed crate or module, its new
    tests, and the cheap static gates it could break, such as
    `cargo test --release -p petir --test no_platform_libm` or
    `bash scripts/check-nostd.sh`. Do not run the full workspace
    suites or the whole `develop` gate set after every stream or every
    commit.
  - **At the end**, on the combined tip that will be pushed, run the full
    integration set: every gate the `develop` merge rule above requires,
    plus the full test suites of the crates the session changed. **This
    final phase is integration test AND debug** (maintainer, 2026-11-26:
    "by final integration test I mean final integration test and debug"):
    when a gate fails, find the cause, fix it on the combined tip, and
    re-run, until the whole set is green. A failure that comes from two
    streams interacting is found and fixed here. A failure is not handed
    back as a report while it is still fixable. Push to `develop` only when
    the set is green.
  - **Why:** the session of 2026-11-26 re-ran the full gate set (about an
    hour on 4 cores) on every intermediate tip while agents were still
    building and testing. Each run competed for the same cores and build
    lock, and the next tip superseded it within the hour.
  - **This changes when the gates run, not what they are.** Nothing merges
    to `develop` without the full set green on the exact commit being
    merged.
  - **Run the final integration test from one checkout, with no other
    build sharing its target directory.** Agent worktrees share the
    workspace `target/`, and a test binary records the
    `CARGO_MANIFEST_DIR` of the checkout that built it. If an agent
    rebuilds a crate's tests while the final run is going, the run can
    execute the agent's binary. That binary reads case files through the
    agent's worktree path, so the tests fail with `NotFound` once that
    worktree is removed. This happened twice on 2026-11-26, in
    `genfoam_msfr_*` and in the `outram-foam-appbuilder-lib` unit tests,
    with paths under `.claude/worktrees/agent-*`. Either finish or pause
    the streams before the final run, or give them their own
    `CARGO_TARGET_DIR`. A `NotFound` path under another checkout is this
    fault, not a code defect: rebuild from the integration checkout and
    re-run.
- **Kovan-reviewed functions are closed to modification (HARD RULE,**
  maintainer 2026-11-05): extend with new code instead; never edit a
  function carrying a kovan review stamp (body, signature, docs, refactor,
  fix) without explicit confirmation from a human maintainer, founder or
  reviewer for that change. Full rule and how to check: `CLAUDE.md`.
- **Avoid writing macros** (maintainer, 2026-11-05): no new `macro_rules!`
  or proc macros; write functions, generics and enums, so the code is
  readable in review and visible to kovan. Using std and dependency macros
  is fine. Full rule: `CLAUDE.md`, "Avoid writing macros".
- **Transcendental maths goes through PETIR, everywhere (HARD RULE,**
  maintainer 2026-11-05). In every crate's non-test code, call `exp`, `ln`,
  `log10`, `log2`, `powi`, `powf`, and transcendentals such as
  `sin`, `cos`, `tan`, `acos`, `atan2`, `sinh`, `tanh`, `hypot`, `cbrt`
  and the rest through `petir::mathf::RealMath` (`x.r_exp()`,
  `x.r_acos()`, `x.r_powi(n)`, ...), never the inherent `f64`/`f32`
  methods (`x.exp()`). The inherent methods take their last bit from the
  platform's C library (glibc, MSVC, Apple, wasm), so a run gives different
  bits on different machines; PETIR's are one implementation everywhere
  (gh:#985). A raw call compiles and runs silently, so the gate
  `crates/petir/tests/no_platform_libm.rs` (`cargo test --release -p petir
  --test no_platform_libm`) must stay green: run it after adding maths, and
  fix any line it lists in code you add. It went red twice on 2026-11-05
  (#1290: 41 calls, then 4 more from new cfMesh code). Full rationale:
  `crates/petir/AGENTS.md` and `crates/petir/src/mathf.rs`.
- **Never declare modules through a macro (HARD RULE,** maintainer
  2026-11-04): every `mod` is a plain line in source, never `mod $m;` in a
  `macro_rules!`. kovan reads `mod` lines without expanding macros, so a
  macro-declared module is missing from review. Full rule: `CLAUDE.md`.

## One version of every dependency, workspace wide (HARD RULE)

**Maintainer direction, 2026-12-17:** "Move kovan up also, lockstep
dependency across workspace", then "Hard rule in agents md pls, as far as
possible, one version of dependency/consistent set of dependencies
workspace wide to avoid dependency hell".

1. **Every third-party version is written once**, in the root
   `[workspace.dependencies]`. A member takes it with
   `<dep>.workspace = true`, or `{ workspace = true, features = [...],
   optional = true }`; it never writes a version of its own, in any
   dependency table, target-gated ones included. A member depends on
   another member by `path` (or `workspace = true`).
2. **One version per crate.** A second entry for the same crate (the
   `-nostd` aliases, `package = "..."`) names the **same version** as the
   first. Changing a dependency's version is a change to the root line
   only, so every member moves together.
3. **A family moves in lockstep.** Crates released together (the
   `kopitiam-*` crates; `egui` / `eframe` / `egui_plot` / `egui_extras`;
   `wgpu` with the egui it pairs with) are bumped together in one change,
   to versions that agree with each other, never one member at a time.
4. **When `Cargo.lock` holds a crate at two versions because of our own
   choice, align it.** A duplicate pulled in by an upstream crate we do not
   control is accepted, recorded on gh:#2139 with who pulls it.
5. **Exceptions are listed, with the reason, in the test.** Today one:
   `toml` 0.8 beside `toml-nostd` 0.9. kovan-notes writes the researcher's
   entity files with `toml` 0.8, so aligning it may change bytes on disk
   and needs the maintainer's approval first (research data rule).
6. **Moving a version runs the full suite** (`cargo test --workspace --lib
   --tests --release`) plus the no_std, wasm and Android gates, since one
   root line moves every member at once.

**Pinned by** `crates/kovan/tests/one_dependency_version.rs`: it reads
every member's `Cargo.toml` (rule 1) and the root's alias pairs (rule 2),
and a fixture shows it catches both kinds of violation.

**State on 2026-12-17.** No member declares a version of its own (kovan,
kovan-review and dhoby-ghaut's `kopitiam-pdf` / `-tokenizer` / `-semantic`
moved to the root that day, with `kopitiam-neovim` 0.2.5 -> 0.4.2 beside
`kopitiam-fonts` 0.1.0). `Cargo.lock` holds 94 of 990 packages at more than
one version; the direct ones (`zip`, `ureq`, `toml`, `thiserror`,
`base64`, `directories`, ...) are listed on gh:#2139.

## Never touch a `human-coded/` folder (HARD RULE)

**Maintainer direction, 2026-12-03:** "no touching my human-coded folder".
Any folder named `human-coded/` (first one:
`crates/outram-mc-libs/tests/human-coded/`) holds code the maintainer
writes by hand. Agents **do not create, edit, rename, move, format, delete
or `git add`/commit anything inside it**, by any route: an edit tool,
`sed`, `cargo fmt`, a workspace-wide refactor or cleanup, a stop hook's
commit, or a fix for a doc or lint finding. Reading it, and building or
running its tests, is fine.

- If something inside needs changing, **say what and why, and leave the
  change to the maintainer.**
- Wiring that lives **outside** the folder (a `[[test]]` entry in a
  `Cargo.toml`, a CI line) is ordinary code, but ask before adding it.
- Workspace-wide sweeps (`cargo fmt`, SPDX headers, path or rename
  refactors) must exclude these folders; check `git status` afterwards
  and restore anything under `human-coded/` you changed.

## No regression pins until there is concrete V&V at unit-test level (HARD RULE)

**Maintainer direction, 2026-11-26:** "Don't need to pin until we get all
physics right", refined the same day: "No pins until there are concrete AI
v&v being done at unit test level." A **regression pin** asserts a model's
own output equals its current value: a re-blessed fixture compared byte for
byte, or a "pinned to the first run" number checked to 1e-3.

**When a pin is allowed.** Only once the pieces the pinned output depends on
have **concrete V&V at the unit-test level**. That means unit tests checking
each piece (a correlation, a closure, a balance, a coupling) against a
reference from outside the model: an analytic solution, the upstream code,
or published data. Each test records its methodology and results (the
"Verification & validation documentation" rule in `CLAUDE.md`). Until then,
do not add a pin, and do not re-pin one after a change. A pin on unfinished
physics fails exactly when the physics gets fixed, and making it pass again
means re-asserting whatever the model now says, which checks nothing.

- **Record the numbers instead,** in the V&V doc and the commit: measured,
  dated, with old and new values and the interpretation (the same V&V
  rule). The record is the evidence; the assert is not needed for it.
- **An existing pin on such a model** is `#[ignore]`d with this reason (or
  turned into a printed record) when a physics change moves it, not
  re-blessed. Un-ignore it and re-bless it once its pieces have that
  unit-level V&V, and say which tests provide it.
- **Not covered, and still required:**
  - correctness checks: energy and mass ledgers, physical invariants, bounds
    derived from the physics (for example "the first relocation does not
    quench the core");
  - code-to-code bit identity against an upstream;
  - correct-physics-is-default tests;
  - benchmark gates designed to be able to fail, and headless determinism
    (same run, same bytes).
- **First use:** `sembawang::bwr_mark1` after the swell fix (gh:#1810).

## Tests that must not regress (HARD RULE)

**Maintainer direction, 2026-12-14:** "ensure there is a section on tests
that must not regress, these will be things maintainers or contributors
define, to ensure fixed behavior stays".

**What they are.** A maintainer or contributor fixes a behaviour (usually a
bug they found by using the software) and names the tests that pin it. Those
tests are then **must-not-regress tests**: the behaviour they pin is decided,
and no later change may undo it.

**Where they are listed.** In the crate's own `AGENTS.md`, under a section
headed **"Behaviour that must not regress"**: one subsection per behaviour,
saying what the behaviour is, who decided it and when (quoted), why it is
pinned (what was broken), and a table of the tests by full path
(`module::tests::name`) with what each pins and the command that runs them.
A behaviour spanning crates is listed in each crate whose tests pin it.

**Rules:**

- **A failing must-not-regress test means the change is wrong.** Fix the
  change. Do not edit the test to pass, loosen its assertions, `#[ignore]`
  it, gate it off, or delete it.
- **Only the maintainer changes the decided behaviour.** If a task seems to
  need it changed, stop and ask, naming the test and the behaviour. Record
  the answer in the crate's list with the date.
- **Renaming or moving one of these tests** updates its row in the same
  change, so the list never names a test that does not exist.
- **Adding one:** when the maintainer or a contributor asks for a fixed
  behaviour to stay fixed, write the test (headless where the behaviour is a
  GUI one, as the egui headless rule already requires) and add its row.
- **Not the same as a regression pin** (the rule above). A must-not-regress
  test pins a *behaviour someone decided*, such as "clicking an artifact
  opens it", not a model's numerical output. The pin rule's restrictions on
  physics outputs still apply: a decided behaviour must not be pinned as a
  model number.

**Lists so far:**

| Crate | Section |
|---|---|
| `kovan` | [`crates/kovan/AGENTS.md`](crates/kovan/AGENTS.md#behaviour-that-must-not-regress-hard-rule): the Mindmap opens an artifact's paper, then goes to the artifact (2026-12-14) |

## Tests never race for the same file: copy or duplicate it (HARD RULE)

**Maintainer direction, 2026-11-27:** "if something is going to race cos of
racing for same file, … the file ought to be copied or duplicated". Binds
every crate and every agent, Claude included.

Tests run in parallel: the threads of one test binary, and several binaries
at once in a workspace run. **No two tests, or two calls of one helper, may
write, delete or rename the same file path.** A test that needs a file it
changes gets its own copy at a path no other test uses.

- **Writing a file:** use a unique path per test or call, e.g.
  `tempfile::tempdir()` or `tempfile::NamedTempFile`, never a fixed name
  such as `std::env::temp_dir().join("x.h5")`.
- **Modifying a shared input** (a reference deck, a git repo, a cache): copy
  it into the test's own directory first and work on the copy. The original
  is read-only to tests.
- **Reading a shared input without changing it is fine**: committed
  reference data, ACE tables, vendored sources.
- **Process-wide state is a shared file too:** a `static` cache, an
  environment variable, a current directory. A test must not depend on
  another test leaving it alone. Key it per test or give the test its own.
- **Do not fix a race by serialising the tests** (`--test-threads=1`, a
  global lock). Give each test its own copy instead.
- **When a test fails in a parallel run but passes alone, look for a shared
  path first**, and fix the test rather than re-running until it passes.

**Why.** The v0.0.6 lockstep release run (2026-11-27) had two failures that
were races, not defects. `outram-mc-libs`' `openmc_xs_details_463` wrote and
deleted one fixed `temp_dir()/var_from_hdf5_463.h5` from tests running in
parallel ("read: NotFound"), and kovan's `answers_are_kept_per_head_only`
lost its answers to a process-wide cache other tests clear (gh:#1880,
gh:#1896). Both pass alone. A red release test blocks the crate and every
crate above it, so a race costs a release, not just a re-run.

## Contain an upstream API our design rules forbid (HARD RULE)

**Maintainer direction, 2026-12-22:** "Hard rule for the box dyn or whatever
else, contain their undesirable API in wrapper functions or objects".

When a dependency's API forces something the design rules forbid (`Box<dyn …>`
or other trait objects, `Box<T>`, a lifetime on a struct, a macro we would have
to write, shared mutability of another kind), **keep it inside wrapper
functions or objects of our own**:

- **One place.** The forbidden construct appears only in that wrapper module,
  which says in its doc comment which upstream API forces it.
- **Nothing leaks.** The wrapper's public signatures follow the workspace rules
  (owned types, enums, `Arc<RwLock<_>>`, `Result` with our error types). No
  caller names the upstream type that forced it.
- **Only when forced.** It is no licence to use the construct in our own
  design; where upstream offers a plain route, take it.

This settles the design rules only. One version of every dependency, licences,
portability and data policy still bind as written.

## Crate-level interfaces may follow SOLID principles (maintainer, 2026-11-03)

**Maintainer direction:** "At the crate level I am ok with interfaces using
SOLID principles … the reason is so we don't introduce lifetimes
unnecessarily."

- **A crate may define a trait as its public interface.** Callers in other
  crates implement it, and the crate consumes it **generically** (`M: Trait` or
  `impl Trait`), never as `dyn Trait`. This covers dependency inversion (a
  library states what it needs, and a downstream physics crate supplies it),
  interface segregation (small traits, one job each), and open/closed (a new
  implementer needs no edit to the library). Example: `raffles::fidelity`'s
  `HighFidelityModel` and `ParametricModel` (gh:#1194).
- **Why:** a generic trait bound lets the library own its implementer by value
  or hold it in an `Arc`, so no lifetime parameter is needed. The alternatives
  this replaces each drag in `'a`: a struct holding `&'a dyn Trait`, a borrowed
  callback `&'a dyn Fn`, or a framework of borrowed references between
  objects.
- **What does not change:** the [Rust design rules](docs/claude-md/rust-design-rules.md)
  still bind. There are still no trait objects (`Box<dyn>`, `&dyn`,
  `Arc<dyn>`), no `Box<T>`, and no lifetime parameters. A closed set of
  variants that the crate itself provides (its models, schemes, routes) is
  still an enum. Traits are for the open seam *between* crates; enums are for
  dispatch *within* a crate.

- **Differential testing whenever there is more than one way to compute the same
  thing** (maintainer, 2026-11-04, gh:#1215). Some situations where it applies:
  - a port alongside its upstream;
  - two ports of the same upstream algorithm;
  - two strategies for the same job, e.g. cfMesh layer thinning vs snappy
    layer collapse;
  - a new solver path beside an old one.

  In each case, run every route on the **same inputs** and compare their
  outputs quantity by quantity. Then:
  1. **Write the predicted agreement before running.** Say which quantities
     should match exactly and which only within a stated tolerance, and why.
  2. **Explain every difference.** An unexplained difference is a finding to
     investigate, never noise to average away.
  3. **Test upstream first where it is runnable.** When upstream can be run
     (OpenFOAM, GeN-Foam, NJOY, cfMesh), the port is checked against it on
     shared cases. Bit-identity is the goal; below `1e-8` relative is
     acceptable only with an explained cause, per `CLAUDE.md`.
  4. **Keep the alternative routes callable** as named options, so the
     comparison can be re-run. Pin the agreement with a test.

  Record the methodology and the comparison table in the V&V record.

## Non-Interactive Shell Commands

**ALWAYS use non-interactive flags** with file operations to avoid hanging on confirmation prompts.

Shell commands like `cp`, `mv`, and `rm` may be aliased to include `-i` (interactive) mode on some systems, causing the agent to hang indefinitely waiting for y/n input.

**Use these forms instead:**
```bash
# Force overwrite without prompting
cp -f source dest           # NOT: cp source dest
mv -f source dest           # NOT: mv source dest
rm -f file                  # NOT: rm file

# For recursive operations
rm -rf directory            # NOT: rm -r directory
cp -rf source dest          # NOT: cp -r source dest
```

**Other commands that may prompt:**
- `scp` - use `-o BatchMode=yes` for non-interactive
- `ssh` - use `-o BatchMode=yes` to fail instead of prompting
- `apt-get` - use `-y` flag
- `brew` - use `HOMEBREW_NO_AUTO_UPDATE=1` env var

## GitHub rulesets: the "Bypassed rule violations" notice is expected

Checked against the repository's rulesets on 2026-10-16
(`gh api repos/theodoreOnzGit/outram-park-backend/rulesets/<id>`):

| ruleset | branch | rules | always-bypass actors |
|---|---|---|---|
| protection for develop | `develop` | no deletion, no force-push, pull request required | `theodoreOnzGit` (the maintainer), `snrthyr`, Repository admin role |
| Protection for main | `main` | no deletion, no force-push, no update, code quality | `theodoreOnzGit` |

- **Check which account is logged in before pushing to `develop`**
  (maintainer direction, 2026-10-22): run `gh api user --jq .login`. The
  founder, `theodoreOnzGit`, may bypass the pull-request rule and push to
  `develop` directly; so may the other always-bypass actors in the table.
  Any other account opens a pull request into `develop` instead.
- **A push to `develop` as `theodoreOnzGit` is allowed.** GitHub prints
  `Bypassed rule violations for refs/heads/develop … Changes must be made
  through a pull request` as a notice, not an error, and the push lands. Do not
  report it as a problem, and do not open a PR to work around it (maintainer
  direction, 2026-10-16).
- **GitHub will NOT stop a push to `main` from this account**, because the
  maintainer bypasses that ruleset too. The only guard is the rule in
  `CLAUDE.md`: never push to `main` unless the maintainer asks for it in so
  many words.
- If a push is ever *rejected* (not merely noticed), stop and report the exact
  error. Never force-push.

## Session Completion

This protocol applies when ending an implementation workflow. It is
subordinate to explicit user, repository, and orchestrator instructions.

1. **File issues for remaining work** with `gh issue create`.
2. **Run quality gates** (if code changed): tests, linters and builds, all in
   release mode (`--release`). Say which suite you ran.
3. **Update issue status**: comment progress on in-progress issues and propose
   closures rather than making them.
4. **Handle git conservatively**: report `git status` and the proposed
   commands, and wait for approval. Do not commit or push unless the user or
   the maintainer's configured stop hook asks for it, and never push to `main`
   without an explicit request.
5. **Hand off**: summarise changes, validation, issue status, and any blocked
   commit/push step with the exact command and error.
