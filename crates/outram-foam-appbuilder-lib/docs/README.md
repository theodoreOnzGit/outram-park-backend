# Documentation

<!-- vv-unverified-banner -->
> ⚠️ **Unverified until validated.** All code in this workspace is **unverified and untrusted** unless a specific verification & validation (V&V) case demonstrates otherwise. V&V cases are human-reviewed and are intended for journal / arXiv publication — that is the trust workflow. See the workspace `VERIFICATION_AND_VALIDATION.md` and `RESPONSIBLE_USE.md`. Not for nuclear facility operation, reactor control, safety-critical, or licensing decisions.


This folder follows the OUTRAM PARK `docs/` convention (introduced
2026-07-10) of three content types, kept deliberately separate:

## ~~`api.md`~~ — auto-generated API reference

**RETIRED 2026-12-15** (maintainer, gh:#2120): the generated API mirrors and `kovan-cli api-docs` were removed; rustdoc (`cargo doc --release -p outram-foam-appbuilder-lib --no-deps`) and kovan's code map read the doc comments directly. The text that was here:

> A single-file Markdown mirror of every public item's doc comment (structs,
> enums, fields, functions, module docs), generated from rustdoc's own JSON
> output via [`rustdoc-md`](https://github.com/tqwewe/rustdoc-md). Regenerate
> it any time with:
>
> ```bash
> kovan api-docs outram-foam-appbuilder-lib
> ```
>
> (needs a nightly toolchain — `rustup toolchain install nightly` — since
> rustdoc's JSON output is nightly-only; the script installs `rustdoc-md`
> itself if it isn't already on `PATH`.) It fully overwrites `api.md`, so hand
> edits there don't survive a regeneration. See
> `outram-park-fork-coolprop/docs/README.md` and `kovan`'s `commands::api_docs`
> own docstring for why this uses the JSON pipeline instead of scraping
> `cargo doc`'s HTML output.

## `code_structure.md` — how the code is laid out (not yet written here)

Markdown describing the crate's file/module structure: what lives where and
why. Hand-maintained, not auto-generated. Not yet written for this crate —
see `outram-park-fork-coolprop/docs/code_structure.md` for the pattern to
follow when it is.

## `latex/` — bite-sized theory -> numerics -> implementation -> walkthrough docs (not yet written here)

Each topic gets a short (<=10 page) series of four `.tex` files, read in
order: **theory** (physics/math on its own terms, no code) ->
**numerical methods** (how that theory becomes a computable algorithm) ->
**implementation** (how *this crate* structures the Rust code for it) ->
**walkthrough** (a concrete worked example, traced function-by-function to a
verified result). Written to double as a script for a video-tutorial
explainer of the topic.

No topic has been written for this crate yet. The full worked example — four
compiled `.tex`/`.pdf` files, a shared `preamble.tex`/`references.bib`, and
the scaffold generator — lives in
`outram-park-fork-coolprop/docs/latex/` (see that crate's `docs/README.md`
for the write-up). To start a new topic here: copy that crate's
`preamble.tex`/`references.bib`/`.gitignore` into this crate's `docs/latex/`,
then either copy `dev/gen_latex_doc.py` from coolprop into this crate's
`dev/` (adjusting paths) or write the four files directly following the same
structure.

## Existing content in this folder

Three hand-maintained items predate (and sit outside) this convention:

- `planned-modules.md` — the OpenFOAM C++ source refs and the planned
  `io::` / `solvers::` module layout.
- `genfoam-port-plan.md` — the GeN-Foam module map, translation order, and
  current port status.
- `ai-fleet-review/` — per-review manifests recording what an AI fleet
  produced and what a human still has to verify. These are **untrusted AI
  drafts with unchecked human-verify lists**, not sign-offs.

## What's *not* here (yet)

- **Auto-generation.** The intended design — regenerating `latex/` and
  flagging `code_structure.md` staleness automatically when `develop` merges
  into `main`, with a contradiction check against any hand-written notes
  before overwriting anything — is specified but **not implemented**. See
  the workspace-root `docs/docs-ci-spec.md`.
- **A `code_structure.md` / `latex/` topic for this crate.** This file only
  establishes the convention here; writing actual content is a follow-up
  task, not done as part of the initial scaffold.
