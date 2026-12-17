# Stamping refresh speed (GitHub #2061)

The stamp states refresh (`stamping::stamp_states`) evaluates the whole
workspace: it loads it, gathers the git facts of every stamp, and runs the
staleness engine (`kovan_common::review::engine::evaluate`). On 2026-12-06 the
maintainer reported that the desktop lagged while kovan was "checking the
function at HEAD". This page records what was measured, what changed, and how
the faster paths were checked against the original ones.

## What made it slow

The time was spent here, measured on this repository (93,491 functions, 243
reviews, 4-core cloud container, warm caches):

| Phase | Time | Cause |
|---|---|---|
| Engine, review loop | 2.3 s of 3.0 s | `TestsAtReview::authorship` copied every commit message of every test that reaches a function, then scanned each one. It ran twice per review. |
| Git facts, `fn_at` | 1.1 s | Every reviewed file was parsed again at its review commit on every refresh. |
| Git facts, `hash_store::items_at` | 1.0 s | Every test-run file's text was read again, only to learn its blob id. |
| Git facts, `lock_fingerprints` | 0.4–0.6 s | Each `Cargo.lock` was read and parsed again. |
| After any commit | about +2 s | The per-`HEAD` answers (file logs, blame, stamp commits) were all dropped, even for files the commit did not touch. kovan's Save commits. |

The stamp dialog also re-ran this whole evaluation to list one function's
blockers, often while the background refresh was running the same one. Each
used all cores but two.

## What changed

1. **The stamp dialog reuses the refresh's evaluation**
   (`states::evaluate_loaded_shared`). It is keyed by the identity of the
   inputs it was made from: `HEAD`, the folder indexes, the `review.md` files
   and `kovan_root.toml`.
2. **A cap on running `git` processes** (`git::GitGate`): all cores but two in
   total, however many refreshes run at once.
3. **Authorship is worked out once per review**, scanning each distinct message
   once. The original is kept as `TestsAtReview::authorship_reference`.
4. **Answers that cannot change are kept for the process**, keyed by full
   commit id (`git_batch::Fixed`, the kept lock fingerprints):
   - the parsed file at a commit;
   - a file's blob id at a commit;
   - a lock's crate fingerprints.

   A file git could not show is asked again next time.
5. **A new `HEAD` carries what still holds** (`git_batch::carry`). This applies
   only when the new `HEAD` descends from the old one:
   - the file logs, last changes and blames of files no commit in `old..new`
     touched are kept;
   - commit times are kept;
   - a stamp's "added in" is kept when its `review.md` was untouched and its
     certified commit was already in history.

   Anything else starts again.

The staleness engine itself still evaluates the whole workspace every time.
With the changes above it takes 0.6–0.8 s, so making it incremental was not
needed. Its answers are unchanged.

## How accuracy was checked

The original paths were the reference throughout.

- **The whole evaluation against the unchanged code.** The full evaluation of
  this repository was written out by the code before any engine change: the
  `Debug` text of the evaluation, the permalinks, the call-graph ids and the
  states, 140 MB. It was written again after the engine, `fn_at`, `items_at`
  and lock changes. `diff`: no line of the reference changed or disappeared.
  The only additions were the entries for the functions this change added,
  since the workspace load indexes the working tree.
- **`fast_authorship_agrees_with_the_reference_on_every_combination`**
  (`kovan-common`): all 11,155 combinations of up to three reaching tests, each
  with no messages, an empty list, or one or two of a human, an agent, a
  session-only or a repeated message. Every one agrees with the reference.
- **`a_new_head_carries_only_what_its_commits_did_not_touch`**: the carry
  against git itself. It covers a commit touching one file, a merge bringing a
  branch's edit, a checkout that is not a descendant, and the rule alone.
- **`a_refresh_after_commits_says_what_a_fresh_run_says`**: on the stamping
  fixture, three new `HEAD`s, each refreshed through the carry and compared
  with a brute-force run (every in-process store dropped):
  - a stamp;
  - an unrelated commit;
  - an edit under a stamp.

  The states and the whole evaluation are identical each time.
- **`bench_refresh_on_a_real_workspace`** (ignored; needs `KOVAN_BENCH_ROOT`):
  the same brute-force check on this repository after a `review.md` commit.
  239 states and 91 MB of evaluation text are identical.

## Results

Measured 2026-12-06 on a `git clone --shared` of this repository at
`human-audit-and-coding-theodore`, in a 4-core cloud container. There was no
derived index cache, so many function ids are minted at `HEAD`.

| Refresh | Before | After |
|---|---|---|
| Warm (nothing changed) | 7.0 s (git 3.5, engine 3.0) | **2.2 s** (git 0.86, engine 0.74) |
| After a `review.md` commit (Save) | 6.2 s (git 3.3) | **3.9 s** (git 1.1) |
| No in-process store (kovan just started) | 34 s | 27 s |
| The stamp dialog's check, while the refresh's evaluation is current | a second whole-workspace evaluation | **reused, no evaluation** |

How the "before" numbers were taken:

- The warm figure is the unchanged code, measured the same day.
- The after-commit figure drops only the per-`HEAD` answers on the new code, so
  it isolates the carry. The commit-keyed caches stay in place, so it understates
  what the old code paid.
- The after-commit load phase (1.7–1.8 s against 0.27 s warm) comes from this
  container's missing derived cache. A folder whose ids were minted at `HEAD` is
  re-indexed when `HEAD` moves. With indexed `kovan.toml` files this phase
  should be near the warm figure; that has not been measured here.

**Quote the warm and after-commit rows.** The "no in-process store" row depends
on the disk cache and on how many folders need refreshing. Times on the
maintainer's desktop have not been measured.

### The stamp dialog in the GUI

`bench_stamp_dialog_on_a_real_workspace` (ignored; needs `KOVAN_BENCH_ROOT`)
drives the Code Review tab headless, with the app's own background refresher.
Frames are drawn as the app draws them, and the stamp dialog opens on a reviewed
function. The clone was first indexed (`kovan-cli index --crates
outram-mc-libs`) so the functions' entries are current; without that, the
check refuses with "index out of date" before doing any work. Measured
2026-12-06, same container:

| Stamp dialog opened | Time to the wizard | Slowest UI frame |
|---|---|---|
| While the first refresh of a fresh process is still running (worst case) | 22.7 s | 9.5 ms |
| After the refresh has settled (the usual case) | **0.42 s** | 3.0 ms |

Before the reuse, the second case evaluated the whole workspace again: 7–9 s
of all-core work (the warm refresh row above), on top of the load.

In both cases every frame stays under 10 ms, so the window never freezes. The
work is on worker threads.

### Re-measured 2026-12-16, after the crate split (#2098)

The same two benchmarks were run on `develop` at `d57a8cefb`, after the
stamping code moved to `kovan-review` (#2098) and the caches moved into
`KovanContext` (#2096). They ran in the same kind of 4-core container, on a
`git clone --shared` of this repository with no other build running.
Prediction before the run: unchanged within noise, because the moves were
`git mv` with paths changed only.

Refresh (`bench_refresh_on_a_real_workspace`, peak resident memory 2.7 GB):

| Refresh | 2026-12-06 | 2026-12-16 |
|---|---|---|
| Warm (nothing changed) | 2.2 s (git 0.86, engine 0.74) | **2.1 s** (git 0.85, engine 0.70) |
| After a `review.md` commit, carried | 3.9 s (git 1.1) | **3.9 s** (git 1.2) |
| The same `HEAD`, no in-process store | 27 s | 17.8 s |
| After a `review.md` commit, not carried (as before #2061) | 6.2 s | 5.9 s |
| First run in a fresh clone (no on-disk hash or message store yet) | 347 s (2026-12-06, before the on-disk stores) | 312 s (git 302 s) |

The carried refresh is still byte-identical to the brute force (241 states,
91 MB of evaluation). The "first run" row is a clone's one-off cost of
building the on-disk stores. The "no in-process store" row (kovan just
started, stores on disk) is the cost on an ordinary launch.

Stamp dialog (`bench_stamp_dialog_on_a_real_workspace`, peak resident memory
3.7 GB):

| Stamp dialog opened | 2026-12-06 | 2026-12-16 |
|---|---|---|
| While the first refresh of a fresh process is still running | 22.7 s, slowest frame 9.5 ms | 17.7 s, slowest frame 8.6 ms |
| After the refresh has settled (the usual case) | 0.42 s, slowest frame 3.0 ms | **0.90 s**, slowest frame 4.1 ms |

The settled case is about 0.5 s slower than on 2026-12-06. The cause is
not known; it is one run each, and it is still under a second with every
frame under 10 ms. **Not measured: the maintainer's desktop.**

This time the clone was not indexed. Since #1776 the call-graph fields
live in a derived cache (`target/kovan/derived`), which a fresh clone lacks,
so every function reads "index out of date" and the dialog benchmark finds no
target. The cache was copied from this indexed checkout (33 MB) instead.

### Memory and CPU, against a weak desktop

The maintainer's target (2026-12-06) is **4 cores and about 12 GB, shared with
KDE Plasma and a web browser**, so 16 GB is never assumed. This container
matches the cores (4 × Xeon at 2.3 GHz) and has 15 GB. Peak resident memory
was measured from `/proc/<pid>/status` (`VmHWM`):

| Process | Peak resident memory |
|---|---|
| Refresh benchmark, including two 91 MB text copies of the evaluation made only to compare them | 2.6 GB |
| Stamp-dialog benchmark: the Code Review tab, refresher and dialog | 3.6 GB |
| `kovan-cli index` of the clone, whole system (rust-analyzer included) | 6.25 GB first run, 4.2 GB when resumed |

kovan runs git and its parallel work on all cores but two: two worker threads
and two `git` processes at most on 4 cores, leaving two cores for the desktop
(`git::GitGate`, `git_batch::side_by_side`).
`kovan-cli index --crates <one crate>` still runs rust-analyzer over every
partition of the workspace, because the tests reaching a function may be in
any crate. On these 4 cores that took over an hour from nothing.
