# AGENTS.md — outram-park-fork-onix

Guidance for Claude Code (and other AI assistants) working in this crate. The
workspace root `CLAUDE.md` binds here as everywhere; this file adds what is
specific to this crate. Added 2026-10-20: the member-crate rule requires one,
and this crate had none.

## `no_std` + `alloc`, with a default `std` feature (gh:#1589, 2026-11-16)

Without its default `std` feature this crate is `no_std` + `alloc`, checked
on a bare-metal target by `scripts/check-nostd.sh` (CI job `no-std` in
`fast-tests.yml`). `std` only turns on `thiserror`'s `std`; everything else is `no_std` + `alloc` already. Keep it that way:

- New code uses `core::` / `alloc::` paths where they exist; every module
  glob-imports `crate::nostd_prelude::*` in `no_std` builds (copy the line
  from any module). Doc-comment examples keep `std::` paths.
- What needs an operating system (printing, files, threads, clocks,
  environment variables) goes behind `#[cfg(feature = "std")]`, on the
  statement or the item.
- No `HashMap` in the library: `BTreeMap` (`alloc`; fixed iteration order).
- A `std` build computes what it did before: `petir::real::Real`, which
  supplies `sqrt`, `floor`, ... without `std`, is imported only there.
- A library dependency must build without `std`; one only tests use belongs
  in `[dev-dependencies]`.

## What it is

An independent pure-Rust translation of **ONIX**
(<https://github.com/jlanversin/ONIX>, MIT, reference commit `7328dc6`). It
builds the Bateman burnup matrix from caller-supplied decay data, one-group
reaction rates and fission yields, and steps the inventory with **order-16
CRAM**, using the same algorithm and coefficients as ONIX
`onix/salameche/cram.py`. It is data-free; the data is meant to come from
`njoy-outram-park-fork`.

**Status: untrusted AI-assisted draft, no human V&V.** Checked 2026-10-20:
- **Verification, not validation:** `tests/vv_bateman.rs` checks CRAM16
  against closed-form Bateman solutions. The README records the measured
  errors (2026-08-04), from 3.8e-15 for a three-member chain to 1.8e-14 for
  atom conservation.
- **Differential run against ONIX 7328dc6 (2026-11-13, gh:#1404):** see
  `verification_and_validation/onix_differential/`. `tests/onix_differential.rs` pins it.
  It found and fixed two port defects (isomer channels, state of excited-parent daughters).
- **Not yet ported:** OpenMC coupling, ONIX's nuclide-data libraries,
  predictor-corrector schemes, order-48 CRAM, and the input and reporting
  machinery.
- **No consumer:** no other crate depends on it (none in any
  `crates/*/Cargo.toml`).

It belongs to the MSRE digital-twin group, with `outram-park-fork-moltres` and
`outram-park-fork-thermochimica` (`docs/claude-md/members-and-dependencies.md`;
scoping in `docs/reactor-scoping/msre.md`).

## Overlap: read before adding depletion code

The workspace has **another CRAM**. `petir::depletion` (`crates/petir/src/depletion/`)
holds order-16 and order-48 CRAM, ported from OpenMC `openmc/deplete/cram.py`
(first in `outram-mc-libs/src/depletion/`, then moved to `petir`). It also
holds OpenMC's depletion integrators, and `outram-mc-libs` depends on it.

- ~~This crate's CRAM16 is a separate translation, from ONIX. Two
  implementations of the same algorithm can drift apart.~~ **CORRECTED
  2026-10-20 (gh:#999, maintainer: "The cram from Onix can go to petir and
  attribute onix"):** this crate's CRAM16 arithmetic now lives in PETIR as
  `petir::depletion::onix_cram::cram16_pfd`, with ONIX's MIT notice in the
  file header and in PETIR's NOTICE. `src/cram.rs` keeps `cram16` (same
  signature) as a thin wrapper, `CramError` (one variant added, `Petir`, so
  the error mapping is total) and `clamp_nonnegative`. The move is pinned
  bit for bit by `tests/cram16_move_fingerprints.rs` (seven cases, all
  identical). `num-complex` was dropped.
- It is still a **different algorithm** from PETIR's OpenMC CRAM16: ONIX's
  parallel partial-fraction sum against OpenMC's sequential IPF, with
  different residues and poles that differ by up to 3 ulps as `f64`. Both
  stay, each faithful to its own upstream.
- ~~**Before changing either one, compare them.** A useful check is a test
  asserting that this crate's `cram16` and `petir`'s order-16 path agree on
  the `vv_bateman` cases. **Not done yet; no such test exists.**~~
  **DONE 2026-10-20:** `petir`'s
  `onix_cram::tests::agrees_with_the_ipf_form_to_round_off` compares them on
  an A→B→C chain, a stiff diagonal and a stiff 4-nuclide loop: worst
  difference 6.87e-15, 0 of 9 entries bit-equal (round-off, as expected).
- **New depletion capability (order-48, integrators) should reuse `petir`**
  rather than being ported a second time from ONIX.

## Provenance (keep it)

- `src/cram.rs` (and the other ported modules) carry the provenance header:
  ONIX, commit `7328dc6`, MIT, relicensed as GPL-3.0-only (the file headers; ~~GPL-3.0-only~~ the crate is **AGPL-3.0-only** since 2026-10-20, gh:#973). Keep it.
- `LICENSE.onix` and `upstream_source/README.md` keep the MIT notice. The
  reference clone is gitignored; only the README is tracked.
- ~~#973 (workspace relicence to AGPL-3.0) will change the crate licence~~ **DONE 2026-10-20**: the crate is AGPL-3.0-only (gh:#973). The
  MIT notice stays.

## Working rules for this crate

- **Upstream is the specification** (root `CLAUDE.md`, "Debugging a port").
- **Data stays in `njoy-outram-park-fork`.** Do not bundle decay, cross-section
  or yield libraries here.
- Release builds only: `cargo test -p outram-park-fork-onix --release`.
- ~~Regenerate `docs/outram-park-fork-onix-api.md` with
  `kovan-cli api-docs outram-park-fork-onix` when a public doc comment changes.~~
  **RETIRED 2026-12-15** (gh:#2120): the mirror and the command were removed.

## Avoid writing macros (workspace rule, 2026-11-05)

Maintainer direction: macros make code harder to read and review. Do not
write new `macro_rules!` or proc macros in this crate; use functions,
generics, enums and plain `match` arms. Using std and dependency macros
(`vec!`, `format!`, derives) is fine. Full rule: root `CLAUDE.md`, "Avoid
writing macros".
