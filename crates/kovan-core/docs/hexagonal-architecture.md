# KOVAN hexagonal architecture: review and design (GitHub #2119, #2102)

> Research, education and V&V only. Written 2026-12-15 on `develop` @ 3b566fa23
> for the maintainer's engineering handover (#2119 §12). Each statement is
> marked **[verified]** (read in the code that day), **[maintainer]** (a
> decision in #2119 or its parent issues), **[proposal]** (this document's
> design, not yet approved), or **[open]** (needs a maintainer decision,
> collected in §8). Nothing here is implemented unless it says so.

## 1. Current state: dependencies and data flow [verified]

### Crate graph
```text
                 petir
                   │
              kovan-common ◄──────────────┬───────────────┬──────────────┐
   (schemas: artifact anchors + RelationKind, review, zotero, code map,
    call graph, fuzzy, mindmap_view; std, syn, regex, pulldown-cmark,
    toml 0.8, sha2, ed25519; wasm-clean, NOT no_std)
       ▲          ▲            ▲              ▲              ▲
 kovan-literature kovan-web  kovan-discovery kovan-codegen  ...
       ▲      (Code Review UI only,   ▲
       │       egui/wasm, read-only)  │
       └──────────── kovan ───────────┘   (138.5k lines: model + Git + GUI + TUI + CLI)
                       ▲
                  dhoby-ghaut
```
No kovan crate is `no_std` today (none has `no_std` in `lib.rs`; none is in
`scripts/check-nostd.sh`).

### Where research data lives and who writes it
| Module (`crates/kovan/src`) | Lines | Filesystem calls | Role |
|---|---|---|---|
| `artifact.rs` | 1907 | 0 | Parse and splice artifact blocks (a heading plus a fenced `toml` block with `[kovan]`) in a paper's Markdown. **Pure.** |
| `node_id.rs` | 344 | 0 | Typed, namespaced node identities. **Pure.** |
| `mindmap_model.rs` | 724 | 0 | The logical mind-map model. **Pure.** |
| `session.rs` | 330 | 8 | `PaperSession`: the one in-memory buffer of an open paper. Refuses a stale save (`ChangedOnDisk`, #777). |
| `relation.rs` | 868 | 10 | Typed relations: writes the relation artifact and back-pointer anchors into **several** files. |
| `connections.rs` | 336 | 9 | Mind-map hyperlinks between concepts. |
| `concept_ops.rs` | 590 | 14 | Create, rename and delete concepts (topics and projects). |
| `entity.rs` | 1318 | 10 | `EntityConfig` (`kovan.toml` of a paper, topic or project). |
| `root.rs` / `project.rs` | 1661 / 986 | 48 / 58 | The library root: folders, bibliography, discovery. |
| `index.rs`, `graph.rs`, `runtime_graph.rs` | | 9 / 7 / 1 | **Derived** knowledge index and graph, rebuilt from the files. |

So the domain logic is mixed with `std::fs` in about ten modules. Six of them
(`session`, `relation`, `connections`, `concept_ops`, `project`, `entity`)
write a paper's or concept's files directly (#2095). The relation and anchor
**types** are already shared in `kovan_common::artifact`, which serves the
wasm web view (#764).

### Data flow today (an annotation linked to a concept)
```text
PdfReaderState (GUI, 49 fields)
  ├─ save_annotations_into_project ──► PaperSession buffer ──► fs::write (stale-checked, #777)
  └─ ConnectionPopup::Add ──► synced_write(session):
         flush session → relation::add_connection(root, ..) → fs::write ×N files → session.reload
KnowledgeIndex::rebuild(root) ──► graph / mind map (derived, re-read from disk)
```

### Git [verified]
`gix` 0.85 is a dependency, built with `sha1, revision, status, blame,
dirwalk, index, attributes` and no commit or network features. 21 files in
`crates/kovan/src` run the `git` command-line tool. **gix 0.85 has no push:**
its `push.rs` only models the `push.default` setting, and `remote::connection`
implements fetch only.

## 2. Target architecture [proposal, on the maintainer's fixed decisions]

```text
                 ┌──────────────────────── kovan-core (no_std + alloc) ───────────────────────┐
                 │ model: NodeId, artifacts + anchors + RelationKind, EntityConfig, notes doc │
                 │ ResearchWorkspace { documents: logical path → Document { text, revision } }│
                 │ apply(&mut ws, ResearchCommand) -> Result<ChangeSet, CommandError>         │
                 │ ChangeSet = [FileChange { path, base_revision, new_bytes | Delete }]       │
                 └──────────▲──────────────────────────────────────────────▲──────────────────┘
                            │ plain data in, ChangeSet out                 │
     desktop adapters (std, in `kovan`)                     web adapters (`kovan-web`, wasm)
     ├ load: fs walk → ResearchWorkspace                    ├ load: ZIP → entries → ResearchWorkspace
     ├ persist: ChangeSet → stale check → atomic writes     ├ persist: ChangeSet → in-memory repo (+ IndexedDB later)
     ├ git: gix (status, commit), git CLI (push)            ├ export: ZIP + manifest
     └ GUI (egui), TUI, CLI, agents ─► ResearchCommand      └ GUI (egui) ─► ResearchCommand
```

* **Ports are enums and plain functions, not traits** [maintainer]. The core
  never calls out to the filesystem. An adapter feeds it data, and it
  returns data (`ChangeSet`) for the adapter to persist. This inversion is
  what lets the core be `no_std` with no port traits at all.
* **One entry point**: `kovan_core::apply(&mut ResearchWorkspace,
  ResearchCommand)`. `ResearchCommand` is `Artifact(..) | Concept(..) |
  Relation(..) | Report(..)` [maintainer]. Variants are added as each writer
  migrates, not designed up front.
* **Where the core lives: a new crate `kovan-core`** [proposal], not a
  converted `kovan-common`. `kovan-common` needs `syn`, `proc-macro2`,
  `regex` and `pulldown-cmark` for code review and Zotero, which are not
  `no_std`. The research-model parts move **down** into `kovan-core`, and
  `kovan-common` re-exports them so every existing path keeps working.
  Dependency direction: `kovan-common → kovan-core`, never the reverse.
* **TOML in the core.** The artifact and `kovan.toml` formats need a TOML
  parser and writer. `toml` 0.9+ builds without `std` (`default-features =
  false`, features `serde, parse, display`); the workspace pins 0.8.23
  [verified]. See §8 Q1: the 0.9 writer must be shown to produce the same
  bytes as 0.8 on real data before any serialiser moves.

## 3. Migrating Flows 1–3 without behavioural change [proposal]
Each step moves code, keeps the old path as a re-export, and changes no
on-disk byte.

1. **Identity:** `node_id` → `kovan_core::node_id` (PR 1, this change).
2. **TOML parity gate:** a test that parses and re-serialises every artifact
   block and `kovan.toml` in a copy of `teddy-kovan-repo` with toml 0.8 and
   with the core's toml, and requires identical bytes (PR 2).
3. **Artifact schema:** `kovan_common::artifact` (anchors, `RelationKind`) →
   `kovan_core::artifact` (PR 3), then `kovan::artifact` (parse and splice)
   (PR 4).
   **Done 2026-12-15 for PR 3, with a split found while doing it
   [verified]:** `kovan_common::artifact` is not only anchors. It also holds
   the Markdown block scanner, built on `pulldown-cmark`, which has no
   `no_std` build (0.12.2 pinned and 0.13.6 latest both need `std`). So the
   relation records, the block types and the pure text helpers moved; the
   scanner stayed in `kovan-common`. PR 4 therefore needs either a `no_std`
   Markdown parser shown to find the same blocks on real libraries, or the
   scanner kept behind the core's `std` feature (§8 Q7).
   **PR 4 done 2026-12-15:** the scanner (behind `std`), `kovan::artifact`
   (as `kovan_core::artifact::literature`) and `Classification` moved; the
   artifact reader and writer use `toml` 0.9 without `std`, pinned to write
   0.8's bytes by `tests/toml_parity.rs` (2232 workspace texts, plus 507 from
   `teddy-kovan-repo` when `KOVAN_PARITY_LIBRARY` points at it). A
   malformed block's message now has 0.9's wording.
4. **Document session:** the buffer and revision half of `PaperSession` →
   `kovan_core::document::Document { text, revision }`, where `revision` is
   the SHA-256 of the bytes last read or written (`sha2` is `no_std`).
   `PaperSession` keeps its API and file I/O and wraps it (PR 5).
   **Done 2026-12-15:** `kovan_core::document::{Document, Revision, Stale}`;
   `PaperSession` holds a `Document`, and its #777 check compares SHA-256
   revisions of the file's *bytes* instead of a second copy of its text.
   One deliberate change: a file that became non-UTF-8 behind the session
   now refuses as `ChangedOnDisk` (it used to fail as `Io`), pinned by
   `a_save_refuses_when_the_file_became_non_utf8`.
5. **Workspace and the first command:** `ResearchWorkspace` and
   `ResearchCommand::Relation(Add | Edit | Delete)`. `relation.rs`'s
   three writers become `apply` plus the desktop persist adapter.
   `synced_write` is retired, because the open session *is* the workspace
   document (PR 6, closes the relation half of #2095).
6. Concepts (`concept_ops`), connections, artifacts and entities follow the
   same pattern, one PR each (PR 7–10).
7. **Flow 1 loading:** `ResearchWorkspace::load(entries)`, where the
   desktop builds `entries` from a directory walk (from `root.rs`'s
   discovery) and the web from a ZIP. Indexes stay derived (`index.rs`), and
   PDFs are referenced, not loaded (hybrid memory model) (PR 11).

## 4. Flow 4: persistence, transactions, Git [proposal]
Five separate operations [maintainer]: **apply ≠ persist ≠ commit ≠ push ≠
export**.

| Operation | Where | What it does |
|---|---|---|
| **Apply** | core | Validates and edits in-memory documents, returning a `ChangeSet`. Never touches storage. |
| **Persist** | adapter | Writes a `ChangeSet` (below). |
| **Commit** | desktop adapter | `gix` commit of persisted files, as Save does today. |
| **Push** | desktop adapter | `git` command line (gix has no push, §8 Q2). |
| **Export** | adapter | ZIP of the workspace (Flow 5). |

**Revision checking.** Every `FileChange` carries the `base_revision` the
core edited from. Persist re-reads each target and compares its hash. **If
any file in the set changed on disk, nothing is written**, and the whole set
is returned as a conflict naming the files. This generalises #777's
`ChangedOnDisk` from one file to a multi-file operation.

**Atomic multi-file writes with recovery.**
1. Write each new file as `<path>.kovan-tmp`.
2. Write a journal `.kovan/pending/<changeset-id>.toml` listing every path,
   its old and new hash, and the temporary file.
3. Rename each temporary file over its target (atomic per file).
4. Delete the journal.

At start-up, a leftover journal is either rolled forward (all temporary files
present, so finish the renames) or rolled back (delete the temporary files).
In both cases the user is told what happened. `.kovan/` is gitignored.

**Errors.** `PersistError::{Conflict(paths), Io(path, kind), Recovered(report)}`
surface in the GUI status line and CLI exit codes. Nothing is retried
silently, and a failed persist leaves the workspace's in-memory edits intact,
so the user can retry or export.

**Browser.** Persist writes into the in-memory repository (a map of logical
path to bytes). Optional durability through IndexedDB comes later. Export is
the durable act on the web.

**No silent loss.** A save that would overwrite unseen changes is refused
(already true for one file, #777). Authored relations live only in the
authored files, so deleting derived caches loses nothing (#1776).

## 5. Flow 5: desktop ↔ web interoperability [proposal]
**Export** (both sides): a ZIP of the library's own tracked files plus
`kovan-export.toml`, which records:
* the format version;
* the source commit (desktop: `HEAD`);
* every file's logical path and SHA-256;
* each submodule's path and recorded commit;
* the standard-corpus documents referenced (by citekey and content hash).

**Not** included: submodule contents, the standard corpus, `target/`,
`.kovan/` caches. Externally managed literature is referenced, not copied
[maintainer].

**Safe extraction** (web import, desktop re-import):
* reject absolute paths, `..`, drive prefixes, symlink entries and duplicate
  names;
* cap the entry count, total uncompressed size and compression ratio;
* normalise to `/` separators and NFC;
* validate that `kovan_root.toml` exists.

**Desktop re-import: a three-way check per file, never a blind overwrite.**
| Desktop file vs export manifest | ZIP file vs manifest | Result |
|---|---|---|
| unchanged | changed | take the ZIP's file |
| changed | unchanged | keep the desktop file |
| changed | changed, differently | **conflict**: the ZIP version goes to `.kovan/import/<id>/`, reported, nothing overwritten |
| absent on desktop | new in the ZIP | add |
| deleted in the ZIP | unchanged on desktop | delete only after the user confirms |

The import is applied through the same persist path (§4), so it is atomic and
recoverable. **Round-trip gate:** export → import → export gives
byte-identical files and the same manifest hashes.

**Large files.** ZIP entries are streamed. PDFs and datasets stay as bytes
referenced by path, not parsed at import, and are loaded on demand.

## 6. PR sequence and gates [proposal]
| PR | Change | Gate (all `--release`) |
|---|---|---|
| 1 | `kovan-core` crate (`no_std` + `alloc`), `node_id` moved, `kovan::node_id` re-exported | node_id tests pass in the core; kovan lib suite unchanged; `check-nostd.sh`, wasm and Android checks; no on-disk change |
| 2 | TOML parity gate (0.8 vs core toml) on a `teddy-kovan-repo` copy | byte-identical, or a reported diff for §8 Q1. **Measured 2026-12-15:** parse then re-serialise with 0.8.23 and with 0.9 (`default-features = false`): `teddy-kovan-repo` 508/508 blocks identical; this workspace's `crates/` 2176/2176 identical, plus 1 doc example that neither version parses (`kovan-common-api.md:14`, not data; that generated file was removed 2026-12-15, gh:#2120). The committed gate test lands with PR 4, the first change that puts a TOML writer in the core (PR 3 needs none: the core only derives serde). |
| 3–4 | Artifact schema and parse/splice into the core | kovan, kovan-common and kovan-web suites unchanged; must-not-regress tests; parity test |
| 5 | `Document { text, revision }`; `PaperSession` wraps it | #777 tests unchanged |
| 6 | `ResearchWorkspace`, `apply`, `ResearchCommand::Relation`; desktop persist adapter with multi-file stale check and journal | relation tests; a new test where a concurrent edit to the second file blocks the whole set; crash-recovery test (journal left behind) |
| 7–10 | Concepts, connections, artifacts and entities through `apply` | per-module tests; zero direct `fs::write` to authored files outside the persist adapter (a grep test) |
| 11 | Flow 1 loading from entries | desktop load equals today's `KnowledgeIndex`, compared on the fixture library |
| 12–13 | ZIP export/import (core manifest; desktop and web adapters); three-way import | safe-extraction tests (zip-slip, bomb); round-trip byte identity; conflict test |
| 14+ | kovan-web literature workspace (egui) on the same core | wasm build; the same command produces the same files as on desktop |

Then the UI issues (#2103 navigation, #2104 annotation and dropdown, #2090
reopen library, #2092 drag and drop, the Craft Report stages) build on
`apply`.

## 7. What stays outside the core [maintainer]
`gix`, the `git` command line, ZIP, Cloudflare, browser caches, `std::fs`,
egui, the TUI and the CLI argument parsing.

## 8. Decisions needed from the maintainer [open]
1. **TOML 0.8 → 0.9+ in the core.** If PR 2 shows byte differences on real
   files, choose between: accept the new formatting (a one-off reformatting
   diff in the user's repositories, semantics unchanged), keep a small
   compatible writer in the core, or bump the whole workspace.
2. **Push.** gix 0.85 cannot push. Keep the `git` command line for push (as
   today) and use gix for status and commit?
3. **Standard-corpus PDFs on a public R2 bucket** are redistribution. Only
   documents whose licence allows it can go there (`corpus_tiers`: `Open` vs
   `Standard`), and proprietary literature never. Who checks each
   document's licence, and are restricted ones served only to the
   maintainer's own sign-in?
4. **Cloudflare account and credentials** are set up by the maintainer (CI
   secrets). Agents do not hold them.
5. **kovan-common's role:** confirm that the research model moves down into
   `kovan-core`, with kovan-common keeping code review, Zotero and code-map
   schemas and re-exporting the moved paths.
6. **Browser persistence:** is export the only durable act on the web at
   first, or is IndexedDB autosave needed in the first web release?
7. **The Markdown scanner in a `no_std` core** (found in PR 3): use a
   `no_std` Markdown parser (to be chosen and shown to find the same blocks
   as `pulldown-cmark` on real libraries), or keep the scanner behind the
   core's `std` feature, which leaves the web build on `std` (wasm32 has
   `std`, so the web is not blocked either way)?
