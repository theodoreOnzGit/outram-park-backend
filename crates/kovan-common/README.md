# kovan-common

**KOVAN** — **K**nowledge **O**riented **V**&V **A**nalysis for **N**uclear
**S**ciences. This crate is part of KOVAN: the shared canonical
types every other `kovan-*` crate speaks in.

> **On crates.io (2026-10-07):** the KOVAN app is published as
> `knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan`, its backronym
> spelled out (`kovan` on crates.io is an unrelated crate). Install it with
> `cargo install knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan`;
> the binaries are still `kovan`, `kovan-cli` and `kovan-tui`, and the library
> is still `kovan`.

> ⚠️ **Research, education and V&V only.** Not for nuclear facility operation,
> reactor control, licensing, safety-critical decisions or emergency response.
> See the workspace `RESPONSIBLE_USE.md`.

**Scope.** The shared data model of KOVAN: documents, symbols, benchmarks,
the code map, the call graph, code-review stamps, annotation anchors and
Zotero items. **The one question it answers:** what is the canonical shape
of a piece of knowledge that every `kovan-*` crate and the web view agree on?

**Knowledge it makes studyable.** This crate is where OUTRAM PARK's own
record-keeping is defined: what a reviewed function is (`review::hash`,
`review::signing`), how a citation is stored (`KovanDocument`, `zotero`),
and how a note stays attached to text after the text changes
(`anchoring`, a port of the Hypothesis client). The two third-party ports
can be read beside their upstream TypeScript and JavaScript files, and the
upstream tests are ported with the same inputs and expected outputs, so a
reader can check each translation and challenge each deviation the module
docs list.

**Status:** AI draft (`maturity = 1` in `Cargo.toml`), not human-reviewed.

## Knowledge in this crate

See the workspace [vision](../../VISION.md).

| Knowledge artifact | In this crate |
|---|---|
| Scientific literature | No physics literature. Ported upstreams (commits and licences in [`NOTICE`](NOTICE)): Zotero (`zotero/zotero` commit `9cbba8c4d281`, `zotero/utilities` commit `4051881d59c6`, `zotero/zotero-schema` commit `b86c79b56479`; AGPL-3.0); Hypothesis client (commit `b4d085a2f893aa6de3b61d8b8bc3ae4d0f24fc1a`, BSD-2-Clause); `approx-string-match` 2.0.0 (commit `fe814eba4d6b6daf88d38179331a14d156a0b5a0`, MIT), which implements Myers' bit-parallel edit-distance search. |
| Mathematical equations | None of physics. The anchoring score (50 quote, 20 prefix, 20 suffix, 2 nearness, normalised to [0, 1]) is stated below and in `src/anchoring/` module docs. |
| Source code | `document`, `symbol`, `knowledge`, `code_map`, `call_graph`, `code_index`, `geometry`, `mindmap_view`, `fuzzy`, `artifact`, `review`, `anchoring`, `zotero` (see the table below). |
| Interactive simulations | None yet. The `build_document` example builds and prints a `KovanDocument`. |
| Visualisations | None committed. `code_map::svg` draws the workspace code map that `kovan` and `kovan-web` show. |
| Verification and validation evidence | `tests/zotero_port.rs` (expected values from Zotero's own test data; results recorded 2026-10-07 in each test's doc comment); `tests/kovan_document_schema_compat.rs` and `tests/review_schema_compat.rs` (stored documents still parse); `src/anchoring/tests/upstream_*.rs` (Hypothesis and `approx-string-match` tests ported) and `src/anchoring/tests/kovan_uses.rs` (predictions written before the run; two score predictions refuted, anchors all correct). No code-to-code run against upstream Zotero yet (#752). |
| Human reviews and corrections | 0 functions carry a kovan human-review stamp (the three `kind = "review"` blocks under `tests/fixtures/review/` are test fixtures). No entry in `docs/human-corrections-to-ai-work.md`. Struck-through corrections in this README and `src/lib.rs` record the module moves of 2026-10-06/07. |

The Zotero and anchoring ports have ported-test evidence; the rest of the
crate is checked by round-trip unit tests only, and nothing is human-reviewed.

## What the crate is

A plain data crate: types, `serde` derives, a builder and a few convenience
constructors, with no pipeline logic. Cross-crate links (a symbol pointing at a
document, a benchmark pointing at a validation case) are carried as the string
IDs defined here rather than as crate-to-crate dependencies. These Rust structs
are the source of truth; BibTeX, TOML and Markdown metadata are generated from
them, never the other way round.

## What it provides

Everything is re-exported at the crate root (`kovan_common::KovanDocument`).

| Module | Types |
|---|---|
| `document` | `KovanDocument`, `KovanDocumentBuilder`, `Author`, `Visibility`, `DocumentType` |
| `symbol` | `KovanSymbol`, `KovanRepository`, `Language` |
| `knowledge` | `KovanCorrelation`, `KovanBenchmark`, `KovanValidationCase`, `GeneratedArtifact` |
| `code_map` | the workspace code map: `CodeMap`, `layout`, `svg` (moved from `kovan`, 2026-10-06) |
| `call_graph` | the call graph `CallGraphDoc` (schema 2), `split` for the web, `merge` (moved from `kovan`, 2026-10-06) |
| `mindmap_view`, `geometry`, `fuzzy` | star layout and canvas arithmetic, `Point`/`Bounds`, the finders' scorer (moved from `kovan`, 2026-10-06) |
| `anchoring` | robust annotation anchoring ported from Hypothesis (#754): W3C `TextQuoteSelector` / `TextPositionSelector` and Hypothesis's `PageSelector`; `describe`/`anchor` for plain text, `describe_in_pages`/`anchor_in_pages` for extracted PDF pages; position, then exact quote, then Myers fuzzy quote match |
| `zotero` | Zotero's item model, schema, CSL-JSON conversion and the `KovanDocument` mapping (2026-10-07, see below) |
| `artifact` | the kovan Markdown artifact scanner and the relation (anchor) types (moved from `kovan`, 2026-10-07, #764) |
| `review` | code review's data model: `kovan_root.toml` reviewer sections, per-folder `kovan.toml`, `review.md` entries, the function hash, stamp signing and verification (#764, #762) |
| `code_index` | building the per-folder `kovan.toml` code index and the per-crate `kovan_links.json` from a rust-analyzer SCIP run, with a rust-analyzer-free refresh (#767) |

~~The table above listed ten modules.~~ **CORRECTED 2026-11-27** — `src/lib.rs`
declares thirteen public modules; `artifact`, `review` and `code_index` were
missing (checked against the `pub mod` lines in `src/lib.rs`).

~~A plain data crate … with no pipeline logic~~ **UPDATED 2026-10-06** (#736):
the last four modules are pure logic (layout, assembly, scoring), moved here
from `kovan` so the wasm Code Review UI (`kovan-web`) can use them; `kovan`
re-exports each under its old path. ~~Still no I/O and no GUI.~~
**CORRECTED 2026-11-27** — still no GUI, but not free of I/O: the desktop-only
`review::signing::keystore` reads and writes the passphrase-encrypted key
files with `std::fs` (checked in `src/review/signing/keystore.rs`). The rest
is pure; the code index's file and `git` I/O lives in `kovan-cli index`.

Unlike its sibling pipeline crates, this one has no stub functions: `src/lib.rs`
states that every public type is implemented and round-trip tested through
`serde_json` and `toml`. Design choices (for example `#[serde(default)]` on the
`Vec` fields of `KovanDocument`, so older stored documents still parse) are
recorded in [`DECISIONS.md`](DECISIONS.md).

~~Dependencies: `serde`, `serde_json`, `toml`.~~ ~~**UPDATED 2026-10-07**:
`serde`, `serde_json`, `toml`, and `regex` (for the Zotero date parser).~~
**CORRECTED 2026-11-27** (checked against `Cargo.toml`): also `petir`
(transcendentals), `pulldown-cmark` (artifact scanner), `syn`, `proc-macro2`
and `quote` (function hashing), `sha2`, `ed25519-dalek` and `base64` (stamp
signatures); and, off wasm only, `argon2`, `aes-gcm`, `getrandom`, `zeroize`,
`chrono` and `directories` (the signing keystore).

## Zotero

`zotero` (GitHub #748, epic #747) ports Zotero's data model so a Zotero
library can be imported into kovan and exported back. It is ported from
Zotero, which is AGPL-3.0; see [`NOTICE`](NOTICE), "Upstream: Zotero".
**Maturity: AI draft**, not yet human-reviewed.

| Module | What |
|---|---|
| `zotero::schema_generated` | `ItemType` (40), `Field` (123), `CreatorType` (37); every item type's fields in order with base fields; CSL mappings; en-US labels only. Generated from zotero-schema `schema.json` v45 by `kovan-codegen`'s `zotero` module; do not edit by hand |
| `zotero::schema` | field validity, base field to type-specific field (`publicationTitle` to `websiteTitle`), primary creator types (`itemFields.js`) |
| `zotero::item` | `ZoteroItem`, `ZoteroCollection`, `ZoteroLibrary`, in Zotero's Web API / translator JSON shape (attachments, Zotero 7 annotations, tags, relations) |
| `zotero::validate` | `ZoteroItem::validate`, and `normalize_fields`, Zotero's move of invalid fields into Extra |
| `zotero::csl` | `item_to_csl_json`, `item_from_csl_json` (`utilities_item.js`) |
| `zotero::date` | Zotero's date parsing (`strToDate`, `parseEDTF`), en-US months |
| `zotero::kovan` | `ZoteroItem` to and from `KovanDocument`, with every lossy field listed |

`KovanDocument` gained one optional field, `zotero_item`, which keeps the
imported item so that Zotero -> kovan -> Zotero loses nothing. Documents
without it load and serialise byte for byte as before
(`tests/kovan_document_schema_compat.rs`). The V&V (methodology and results)
is in the doc comments of `tests/zotero_port.rs`; expected values come from
Zotero's own test data, since running upstream is not yet authorised (#752).

### Anchoring (GitHub #754, 2026-10-07)

`anchoring` keeps an annotation attached to its text after the text is
edited, the way Hypothesis does. It is a port of the Hypothesis client's
anchoring (`match-quote.ts`, `html.ts`, `pdf.ts`, `types.ts`,
`util/normalize.ts`; BSD-2-Clause) and of the `approx-string-match`
library it uses (Myers' bit-parallel edit-distance search; MIT). Commits
and licences are in [`NOTICE`](NOTICE).

- **Describe**: a text and a `char` range give a position selector and a
  quote selector (the exact text plus 32 characters either side); paged
  text adds a page selector.
- **Anchor**: the position is tried first and accepted only if the text
  there still equals the quote; then exact occurrences of the quote; then
  the fuzzy search (at most `min(256, quote/2)` edits). Candidates are
  ranked by upstream's score: 50 quote, 20 prefix, 20 suffix, 2 nearness
  to the old position, normalised to [0, 1]. The result names the
  strategy and the score, or is `Orphaned`. As upstream, there is no score
  threshold; a caller can apply one.
- **Paged text** ignores whitespace when matching, as upstream's PDF
  path, because re-extraction moves spaces and line breaks.
- Offsets are Unicode scalar values (`char`s), as the W3C model
  specifies; Hypothesis counts UTF-16 code units.
- Not ported: DOM-only selectors (`RangeSelector`, `MediaTimeSelector`,
  `EPUBContentSelector`, `ShapeSelector`) and the NFKD normalisation in
  `translateOffsets`. Deviations are listed in each file's module doc.

V&V: upstream's own tests are ported with the same inputs and expected
outputs (`src/anchoring/tests/upstream_*.rs`), and
`src/anchoring/tests/kovan_uses.rs` checks kovan's three uses (a PDF
quote after re-extraction, a note quote after edits around and inside it,
a function's lines after insertions and light edits), with predictions
written before the run and the measured scores. Two score predictions were
refuted (an insertion of k characters in the context costs about 2k edits
in upstream's fixed-length window); the anchors themselves were all
correct. Nothing in kovan uses this module yet: wiring it into review
stamps, `[[relation]]` anchors or PDF highlights is a maintainer decision.

## Example

```bash
cargo run -p kovan-common --release --example build_document
```

~~The public API mirror is `docs/kovan-common-api.md`.~~ (**retired 2026-12-15**, gh:#2120: generated API mirrors removed; `cargo doc --release -p kovan-common --no-deps` renders the doc comments).

## Bookkeeping status

> Maintainer sign-off tracker (see the workspace `CLAUDE.md` "Bookkeeping
> pass" command). A crate is **complete** only once the maintainer has
> personally signed off on BOTH axes below.

| Axis | Status |
|---|---|
| Verification & Validation (V&V) — human-reviewed | ❌ Not yet manually checked |
| Human / user interface — human-reviewed | ❌ Not yet manually checked |

**Status: INCOMPLETE** until both axes are manually checked and cleared by the maintainer.

## License

~~GPL-3.0.~~ **AGPL-3.0-only since 2026-10-07**, like all of kovan (see [`NOTICE`](NOTICE)). Part of the [OUTRAM PARK](../../README.md) workspace.
