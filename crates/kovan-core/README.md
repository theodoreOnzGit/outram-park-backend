# kovan-core

**KOVAN-CORE**: **K**nowledge **O**riented **V**&V **A**nalysis for
**N**uclear sciences, **CORE**. The kovan family's portable research
engine.

> ⚠️ **Research, education and V&V only.** Not for nuclear facility operation,
> reactor control, licensing decisions, safety-critical decision-making,
> emergency response, safeguards- or security-sensitive analysis, real-time
> plant monitoring or operational digital-twin deployment. See the workspace's
> `RESPONSIBLE_USE.md`.

## Scope
**The one question it answers:** *what is the research data, and what does
a research operation do to it, independently of where the data is stored or
which screen changed it?*

kovan is moving to a hexagonal architecture (GitHub #2102; handover #2119):
one research engine, several interfaces.
- **This crate is the engine.** It holds the canonical research model, and
  every authored-data change goes through one `ResearchCommand` interface.
  It is `no_std` + `alloc` and never touches a filesystem, Git, a browser or
  a GUI.
- **Desktop kovan** (filesystem, Git) and **kovan-web** (wasm, ZIP) are
  adapters around it.

The design, its PR sequence and the open decisions are in
[`docs/hexagonal-architecture.md`](docs/hexagonal-architecture.md).

## Status (2026-12-15)
- **Implemented:** `node_id`, typed and namespaced research identities, moved
  from `kovan`, which re-exports it as `kovan::node_id`.
- **Implemented (PR 3):** `artifact`, the parser-free half of the artifact
  model: the relation (anchor) records, the scanned-block types and the pure
  `render_block` / `heading_span` / `line_of` helpers, moved from
  `kovan_common::artifact`, which re-exports them. The Markdown scanner stays
  in `kovan-common`: `pulldown-cmark` has no `no_std` build.
- **Implemented (PR 4):** `artifact::literature`, the literature artifact
  schema, reader (`parse_document`) and writer (`render_artifact_block`),
  moved from `kovan::artifact`, which re-exports it; `artifact::scan`, the
  Markdown block scanner, moved from `kovan-common`; and `classification`,
  moved from `kovan::entity`. TOML is read and written with `toml` 0.9
  without `std`; `tests/toml_parity.rs` pins that it writes the same bytes as
  0.8. The scanner and `parse_document` need the `std` feature
  (`pulldown-cmark` has no `no_std` build).
- **Implemented (PR 5):** `document`, one file's buffer and the SHA-256
  revision it is based on; `kovan::session::PaperSession` wraps it.
- ~~**Not implemented yet:**
  `ResearchWorkspace` and `ResearchCommand`. They move in over the PRs listed
  in the design document.~~ **CORRECTED 2026-12-15:** both exist.
  `workspace::ResearchWorkspace` holds the open documents, and
  `command::ResearchCommand` (`Relation`, `Artifact`, `Link`, `Section`,
  `Rewrite`) is the one entry point for authored-data changes (PR 6 and
  #2095). `research::concepts` plans concept-path moves (#2102), and `interop`
  holds the ZIP manifest and re-import plan (Flow 5).
- **Implemented (#2133, 2026-12-17):** `entity`, the `kovan.toml` schema
  (`EntityConfig`, `EntityKind`, `Access`, `StorageMode`, `SourceRef`,
  `CiteKey`, `SchemaError`), moved from `kovan_notes::entity`, which
  re-exports it and keeps the file operations (`EntityFiles`: load, save,
  writing with `toml` 0.8, so the bytes on disk are unchanged).
  `EntityConfig::from_toml` reads it without `std`, so the browser reads the
  same files; `SourceRef::pdf` is now a `String` path.
- **Implemented (#2133 step 2, 2026-12-17):** `archive` (feature `zip`,
  needs `std`): `read_zip` and `write_zip`, the library ZIP's bytes, moved
  from `kovan_notes::interop` (re-exported there) so the browser and the
  desktop share them; and `library::Listing`, a library's concepts and
  papers listed from its files in memory by the desktop index's rules
  (`no_std`), pinned against `KnowledgeIndex` by `kovan-notes`'
  `a_zip_lists_the_same_concepts_and_papers_as_the_desktop`.

## Bookkeeping status

> Maintainer sign-off tracker (see the workspace `CLAUDE.md` "Bookkeeping
> pass" command). A crate is **complete** only once the maintainer has
> personally signed off on BOTH axes below.

| Axis | Status |
|---|---|
| Verification & Validation (V&V) — human-reviewed | ❌ Not yet manually checked |
| Human / user interface — human-reviewed | ❌ Not yet manually checked |
