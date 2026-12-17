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

### 4.1 Detailed design (2026-12-15) [~~design, NOT implemented~~ **implemented 2026-12-15**]
Reviewed against `develop` at `054d94967`. ~~Implementation waits for the
maintainer (Milestone A does not implement Flows 4–5).~~ **CORRECTED
2026-12-15:** the maintainer allowed Flows 4–5 ("u can do 4-5"). The
persist algorithm and recovery are in `kovan/src/research_store.rs`
(`persist`, `recover`), with the differences listed under "As
implemented" at the end of this section.

**What exists that this reuses [verified].**
- Commit is already `gix` with no `git` binary: `repository.rs`
  (`save_repository_with_message`, `commit_corpus_repos`, its tree builder
  around l.278). Flow 4's *commit* is that function, unchanged.
- Push is already the `git` command line: `save_push.rs` (`push_after_save`,
  `Command::new("git")` at l.1058), with its pinned safety rules.
- Temporary-file-and-rename is already the write pattern in 8 places
  (`root.rs:781`, `index.rs:241`, `project.rs:372`, `recent.rs:111`,
  `bookmarks.rs:326`, `zotero/import.rs:493`, `stamping/hash_store.rs:226`,
  `concept_ops.rs:377`). The persist adapter uses the same pattern, once, in
  one helper.
- `.kovan/` is already the gitignored state directory (`root.rs` `STATE_DIR`,
  pinned by `root.rs` tests at l.1373/1456).
- Per-file staleness is `kovan_core::document::{Revision, Stale}` (PR 5).

**Types.** The core holds only data. The desktop and web adapters each match
on these enums.
```rust
// kovan-core
pub enum DocKey { Mindmap, Paper(String) /* more variants as writers move */ }
pub struct FileChange { pub key: DocKey, pub base: Option<Revision>, pub new_text: String }
pub struct ChangeSet { pub changes: Vec<FileChange> }   // ordered, one entry per key
// desktop adapter (kovan)
pub enum PersistError {
    Conflict(Vec<(PathBuf, Stale)>),       // nothing written
    Io { path: PathBuf, kind: io::ErrorKind, written: Vec<PathBuf> },
    Recovered(RecoveryReport),
}
```
`DocKey` → path is the adapter's job (`KovanRoot::mindmap_markdown`,
`KovanRoot::paper_markdown`), because a paper's path depends on its
`kovan.toml` year, which the core does not read.

**Persist algorithm (desktop).**
1. *Check.* For every change, read the target's current bytes (absent means
   `None`). `base == None` and the file exists is a conflict (someone created
   it). `Some(b)` and the file is absent is allowed, as in #777 (nothing is
   left to lose). Otherwise compare `Revision::of(current)` with `base`.
   **Any conflict refuses the whole set before a byte is written.**
2. *Stage.* Write each `new_text` to `<path>.kovan-tmp` and `fsync` it.
3. *Journal.* Write `.kovan/pending/<id>.toml`, where `id` is the SHA-256 of
   the change set. It holds the format version, then for every entry the
   path, `base`, the new revision and the temp path. `fsync` it.
4. *Commit the files.* Rename each temp over its target, in `ChangeSet`
   order. Rename is atomic per file on the same filesystem; the temp is
   created beside the target for that reason.
5. *Clear.* Delete the journal, then mark each `Document` saved.

**Deletions (#2124, 2026-12-16).** A `DeleteChange` is checked like a write
(the file must still hold its `base`), journalled with no new revision
(journal format 2), stages nothing, and is deleted in step 4. In recovery a
deletion counts as staged, so it rolls forward or back with its set.

**Recovery (at library open and before every persist).** For each journal:
- every target already has its new revision: delete the journal (done);
- every temp file is present and holds its new revision: finish the
  renames (*roll forward*);
- otherwise: delete the temps; targets still at `base` are untouched (*roll
  back*).

Either way the GUI status line and the CLI print which files were finished
or restored. A journal whose targets match neither revision is left in place
and reported, never guessed at.

**What is not changed by Flow 4.**
- Commit stays an explicit Save (no auto-commit), and push stays after Save
  with `save_push`'s rules.
- `kovan.toml`/`review.md` code-review writers are not research documents
  and keep their own writers.
- `.kovan/` stays derived and gitignored, so deleting it loses no authored
  data (#1776).

**Gates for its implementation.**
- A conflict test: the second file of a set is changed on disk, and nothing
  is written.
- Crash tests that stop after each of steps 2–4 and reopen: roll forward or
  back, and the right bytes on disk.
- The #777 must-not-regress tests.
- The #2095 golden test (`relation_writes_are_byte_identical_to_the_pre_2095_writers`).
- `git status` shows no `.kovan-tmp` or journal after a successful persist.

**As implemented (2026-12-15), where it differs from the above.**
- **Steps 2 and 3 are swapped: the journal is written before any temp.**
  In the order above, a crash after staging but before the journal leaves
  `.kovan-tmp` files that no journal names, so recovery never removes them
  and `git status` shows them. Journal-first means every temp a crash can
  leave is named; a missing or half-written temp cannot match its new
  revision, so the set rolls back and the temp is deleted. Tests:
  `a_crash_after_the_journal_rolls_back`, `a_crash_while_staging_rolls_back`.
- **Roll forward** accepts each entry whose target already holds the new
  revision *or* whose temp does, so a crash between renames (some temps
  already renamed away) finishes rather than being left in place
  (`a_crash_between_renames_rolls_forward`).
- **The journal records `before`, the revision on disk at the check,**
  rather than the document's `base`: they differ when a file was deleted
  since it was read (#777 writes it afresh), and roll back must compare
  against what it would actually restore.
- **The error is `research_store::StoreError`**: `Conflict(Vec<(PathBuf,
  Option<Stale>)>)` (`None`: the file was created by someone else since it
  was read as absent; every conflict is listed), `Recovered(Vec<RecoveryReport>)`,
  `Io { path, write, source }` and `Apply(ApplyError)`. `Io` does not list
  the files already written: after a rename failure the journal is kept,
  and `recover` reports them.
- **Recovery runs at library open in the GUI** (`HomeState::open_dir`, on
  the status line) and before every persist. No CLI command writes
  through `research_store` yet, so the CLI has no separate call.
- **Not verified:** a real power cut. The crash tests stop the algorithm
  after each step and run `recover`; they show the logic, not that the
  `fsync`s reach the device. Directory `fsync` is Unix-only.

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

### 5.1 Detailed design (2026-12-15) ~~[design, NOT implemented]~~ [implemented on the desktop, 2026-12-15; see §5.2]
**What exists that this reuses [verified].**
- `zip` 2.2 (`deflate`) is a workspace dependency.
- `commands/derived_cache.rs` already writes a ZIP with a manifest and
  unpacks one with `safe_entry` (only normal path components; a zip-slip test
  at l.237).
- Flow 5's extractor generalises `safe_entry` rather than writing a second
  one, and moves it into the adapter shared by desktop and web.

**Manifest `kovan-export.toml`.**
```toml
format = 1
exported_at = "2026-12-15T00:00:00Z"
source_commit = "<40 hex or empty>"       # desktop: HEAD of the kovan repo
[[file]]
path = "papers/2020/smith2020/smith2020.md" # '/'-separated, NFC, repo-relative
sha256 = "<64 hex>"
[[submodule]]
path = "corpus/open"; commit = "<40 hex>"
[[corpus_ref]]
citekey = "njoy2016"; sha256 = "<64 hex>"  # referenced, never copied
```
- *Which files:* the kovan repository's tracked files (from the `gix` index,
  the same list Save commits), minus `.kovan/`. Submodule contents and the
  standard corpus are not included.
- *Determinism:* entries are sorted by path, with fixed timestamps and
  permissions. So exporting the same tree twice gives identical bytes, and
  that is a test.

**Extraction limits (web import and desktop re-import).**
- Refuse: absolute paths, `..`, drive or UNC prefixes, symlink entries,
  duplicate names after normalisation, and names that differ only by case
  (Windows/macOS).
- Caps: 100 000 entries, 2 GiB uncompressed total, and a compression ratio
  of 100:1 per entry. The caps are constants in the core, so desktop and web
  agree.
- Every entry's SHA-256 must match the manifest, or the import is refused
  before anything is written.

**Desktop re-import: three-way per file.**
- The base is the manifest's `sha256` (the export the ZIP came from), the
  desktop side is the file now, and the ZIP side is the entry.
- The result is an ordinary `ChangeSet` (adds and edits), plus a list of
  conflicts and a list of deletions waiting for the user's confirmation.
- The `ChangeSet` goes through §4.1's persist, so an import is staleness-checked
  and recoverable like any edit.
- Conflicting ZIP versions are written to `.kovan/import/<id>/` (derived
  space) and listed. Authored files are never overwritten.

**Web side.**
- The browser holds a `ResearchWorkspace` built from the ZIP's entries (§3
  step 7, `load(entries)`).
- Persist writes into an in-memory map; export writes a new ZIP whose
  manifest's `source_commit` is the imported one, so a desktop re-import
  three-ways against the right base.

**Gates for its implementation.**
- Round trip: export → import → export gives identical ZIP bytes and
  manifest hashes.
- The zip-slip, symlink, duplicate-name, ratio-bomb and oversize tests, plus
  a hash-mismatch test.
- The three-way table, one test per row.
- Reading `teddy-kovan-repo` exported and re-imported changes no file.

### 5.2 As implemented (2026-12-15) [verified by tests]
- **Core** (`kovan_core::interop`, `no_std`): `Manifest` and its TOML,
  `safe_entry_name`, `check_entries` (caps as constants), `verify`, the
  three-way `decide` and `plan_reimport`.
- **Desktop adapter** (`kovan::interop`): `export` (tracked files from the
  `gix` index; submodules by gitlink; `.kovan/` left out), `write_zip`
  (deterministic), `read_zip` (every check before anything is written; no
  entry yields more than it declares), and `reimport`. CLI: `kovan-cli
  export-zip --library <dir> --out <zip>`, `kovan-cli import-zip --library
  <dir> --zip <zip> [--confirm-deletions]`.
- **Deviation from §5.1, the manifest.** §5.1 makes `sha256` both the
  three-way base and the hash each entry must match, which cannot both hold
  once the web side has edited a file. A `[[file]]` therefore carries
  `sha256` (what the entry holds, checked) and, when edited since its
  source export, `base_sha256` (the base), or `added = true` (no base);
  `[[removed]]` lists the source export's files the ZIP no longer holds.
- **Deviation, extraction.** A name not in NFC is refused, not normalised,
  so the name written is the name hashed. ~~`safe_entry` in
  `commands/derived_cache.rs` is not yet replaced by `safe_entry_name`.~~
  **CORRECTED 2026-12-16 (#2123):** it now calls `safe_entry_name`, so
  there is one extractor check.
- **Binary files, decided 2026-12-16 (#2123, maintainer: "hash"):**
  ~~binary files are set aside under `.kovan/import/<id>/`, never written,
  because `FileChange` carries text and a bytes variant changes the persist
  journal's format~~. `ChangeSet` gained `binaries: Vec<BinaryChange>`
  (path, base revision, bytes; additive). The writer checks, journals,
  stages and renames them with the text files, all or nothing. The
  journal already named every file by SHA-256 (`before`, `new`), so it
  records a binary file the same way and **its format is unchanged**
  (`format = 1` then; ~~unchanged~~ it went to 2 the same day for
  deletions, below); recovery is the same code. Bytes are staged at
  `<path>.kovan-tmp` beside the target, as text is, not beside the journal,
  so the final rename never crosses a filesystem.
- **`[[corpus_ref]]`, defined 2026-12-16 (#2123):** ~~written empty~~. A
  standard-corpus document is referred to when a notes paper is filed
  under one of its names (`<papers>/<key>/` or `<papers>/<year>/<key>/`
  holding the entity marker), or a tracked text file
  names its node id `corpus:literature/<id>`. Listed once, by citekey, with
  its PDF's SHA-256 from the exporter's corpus checkout, or no hash when
  the PDF is not there (`sha256` became optional; additive).
- **Confirmed deletions, decided 2026-12-16 (#2124, maintainer: "format
  bump now"):** ~~need a delete in the change set~~. `ChangeSet` gained
  `deletions: Vec<DeleteChange>` (path, base revision; additive). The
  writer checks each like a write (the file must still hold its base; one
  already gone is skipped), journals it with no `new`, stages nothing, and
  deletes it at the rename step; recovery rolls it forward or back like
  any entry. **The persist journal is format 2**: `new` is optional;
  format-1 journals still recover. `reimport_with(root, zip, true)` /
  `--confirm-deletions` deletes the files the ZIP removed and this library
  left unchanged; without it they are only listed.
- **Not done yet:** the web side has no literature front
  end yet. ~~the `teddy-kovan-repo` gate was not run here (that repository
  is not in this session).~~ **Run 2026-12-16 (#2123)** on a fresh clone
  at `fd5e3f3`: `export-zip` (249 files, 3 submodules referenced by commit,
  7 `[[corpus_ref]]`, no hashes because that machine had no corpus
  checkout), `import-zip` into a copy: 249 considered, **0 written**, `git
  status` clean, no `.kovan/` left; exporting the copy gives the same
  entries, byte for byte (`diff -r` of the unpacked ZIPs empty).
- **Gates met:** round trip (export, re-import into a clone, export:
  identical bytes; export twice: identical); zip-slip, absolute path,
  symlink, unlisted entry, ratio bomb and hash mismatch refused with the
  library unchanged; duplicate, case clash, oversize and too many entries
  refused in the core; the three-way table one assertion per row.

### 5.3 Craft Report on the one writer (2026-12-16) [implemented]

Reports (#2105–#2118) are a new command, `ResearchCommand::Report`, planned
in `research::report` (pure: the document text in, the new text out) and
persisted by `research_store::run` like every other command; nothing writes
a report another way. The document is ordinary artifacts. Because only a
level-1 heading starts an artifact (`artifact::scan`), every report item is
a `#` block and a subnode names its parent in `[report] parent`; the depth
is derived. A report command refuses a document a rewrite could lose text
of (an unreadable block, or a `#` heading that is not an artifact).
Creating a report writes its project `kovan.toml` in the same change set.
Archives and reviewer documents are `Rewrite` change sets of new files
(text, or binary by hash, §5.2), so they are journalled and never
overwrite.

**Concepts from a report (#2109, #2112, 2026-12-16).** Save to Concept Map
and Store Concept are `ReportCommand::StoreConcepts`: the nodes'
`[report] concept` and each new topic's `kovan.toml` (under
`topics/reports/<slug>/`) are one change set, so the map never gains a
concept the report does not record, or the reverse. Evidence links then
become relations, one `RelationCommand::Add` each, from the paper or
artifact to the concept: those are separate change sets, and one that fails
is reported with the concepts left stored. Renaming a stored node's concept
is a `Rewrite` of its `kovan.toml`, checked against the file as read.
`LinkConcept`/`UnlinkConcept` store references to existing concepts, never
copies; `SetReminder` and `research::report::hints` are #2112's reuse
hints, computed from the document alone. These fields are additive and
optional: a report written before them loads unchanged.

## 6. PR sequence and gates [proposal]
| PR | Change | Gate (all `--release`) |
|---|---|---|
| 1 | `kovan-core` crate (`no_std` + `alloc`), `node_id` moved, `kovan::node_id` re-exported | node_id tests pass in the core; kovan lib suite unchanged; `check-nostd.sh`, wasm and Android checks; no on-disk change |
| 2 | TOML parity gate (0.8 vs core toml) on a `teddy-kovan-repo` copy | byte-identical, or a reported diff for §8 Q1. **Measured 2026-12-15:** parse then re-serialise with 0.8.23 and with 0.9 (`default-features = false`): `teddy-kovan-repo` 508/508 blocks identical; this workspace's `crates/` 2176/2176 identical, plus 1 doc example that neither version parses (`kovan-common-api.md:14`, not data; that generated file was removed 2026-12-15, gh:#2120). The committed gate test lands with PR 4, the first change that puts a TOML writer in the core (PR 3 needs none: the core only derives serde). |
| 3–4 | Artifact schema and parse/splice into the core | kovan, kovan-common and kovan-web suites unchanged; must-not-regress tests; parity test |
| 5 | `Document { text, revision }`; `PaperSession` wraps it | #777 tests unchanged |
| 6 | `ResearchWorkspace`, `apply`, `ResearchCommand::Relation`; desktop persist adapter with multi-file stale check ~~and journal~~ (**changed 2026-12-15**, maintainer: Flows 4–5 are not implemented in Milestone A; the journal and staged renames of §4.1 come with Flow 4, and PR 6 writes the files in place, as today, after checking every base first) (**changed again 2026-12-15**, maintainer: "u can do 4-5"; PR 6 landed as `809c52fd5` without the journal, and Flow 4's journal followed in the next commit) | relation tests; a new test where a concurrent edit to the second file blocks the whole set; crash-recovery test (journal left behind) |
| 7–10 | Concepts, connections, artifacts and entities through `apply` | per-module tests; zero direct `fs::write` to authored files outside the persist adapter (a grep test) |
| 11 | Flow 1 loading from entries | desktop load equals today's `KnowledgeIndex`, compared on the fixture library |
| 12–13 | ZIP export/import (core manifest; desktop and web adapters); three-way import | safe-extraction tests (zip-slip, bomb); round-trip byte identity; conflict test |
| 14+ | kovan-web literature workspace (egui) on the same core | wasm build; the same command produces the same files as on desktop |

Then the UI issues (#2103 navigation, #2104 annotation and dropdown, #2090
reopen library, #2092 drag and drop, the Craft Report stages) build on
`apply`.

### #2095 status (2026-12-15) [implemented]
Every write to a notes file now goes through `kovan::research_store`
(check every base, journal, stage, rename; design §4.1):
- relations (`kovan::relation`, `ResearchCommand::Relation`);
- the artifact-delete cascade (`ResearchCommand::Artifact`, now one change
  set; its doc's "NOT a cross-file transaction" is struck through);
- mind-map links (`kovan::connections`, `ResearchCommand::Link`);
- project-folder sections (`kovan::project`, `ResearchCommand::Section`,
  journalled in the folder and tidied away);
- concept rename/move/delete (`kovan::concept_ops`,
  `ResearchCommand::Rewrite` of the plan's change set; the folder move
  follows the files, as before);
- `PaperSession::save_document` itself.

The GUI's open paper takes part through `*_with_session` (relations, the
cascade, concept operations): its buffer is edited and saved with the
change; `synced_write` and the reader's save-then-reload are gone.

**Outside the writer, deliberately, recorded here:**
- `EntityConfig::save` (a `kovan.toml` config written whole, not a notes
  file; concept operations' `kovan.toml` edits do go through the writer);
- `EntityConfig::save_paper`'s notes stub, now `create_new`, so it can
  never overwrite;
- `project::write_index` (a generated, derived `kovan.toml`);
- `zotero::import`'s bibliography append (authored, but not a notes file;
  a candidate for the next writer to move).

**Planning not yet in the core (#2102):** concept operations still plan in
kovan, because they read `KnowledgeIndex` and `EntityConfig`;
`ResearchCommand::Rewrite` carries their change set.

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
   **RESOLVED 2026-12-15** (maintainer: "Q7 is fine, as long as I can view
   markdown in browser and cross platform"): the scanner stays behind
   `std`, with `pulldown-cmark`. The condition holds: kovan-core with its
   default `std` feature builds for `wasm32-unknown-unknown` (checked
   2026-12-15 with PR 6), and the `no_std` build without the scanner
   builds for `x86_64-unknown-none`.
