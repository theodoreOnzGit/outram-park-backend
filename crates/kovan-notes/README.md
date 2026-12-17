# kovan-notes

**KOVAN-NOTES**: **K**nowledge **O**riented **V**&V **A**nalysis for
**N**uclear sciences, **NOTES**. The kovan family's library layer: research
notes and their Git storage.

> ⚠️ **Research, education and V&V only.** Not for nuclear facility operation,
> reactor control, licensing decisions, safety-critical decision-making,
> emergency response, safeguards- or security-sensitive analysis, real-time
> plant monitoring or operational digital-twin deployment. See the workspace's
> `RESPONSIBLE_USE.md`.

## Scope
**The one question it answers:** *where do my research notes live on disk,
and how are they read, changed, committed and synced?*

The crate is the filesystem and Git adapter around the portable research
engine in `kovan-core`. It holds:
- the knowledge root, project and index (`root`, `project`, `index`,
  `entity`, `relation`, `graph`, `connections`);
- the research store and records (`research_store`, `research_record`,
  `artifact`, `classify`, `concept_ops`, `session`, `fingerprint`);
- Git storage and sync (`repository`, `advanced_git`, `save_push`, `sync`);
- the literature corpus (`corpus`, `corpus_citekeys`, `corpus_repos`,
  `corpus_tiers`, `standard_corpus`, `ingest`, `zotero`);
- ZIP export and re-import (`interop`), and small helpers (`autocomplete`,
  `collection_picker`, `recent`, `util`).

It has no GUI. The desktop app, CLI and TUI are in `kovan`, which re-exports
every module here under its old path (`kovan::research_store` and so on).

## Status (2026-12-15)
- **Implemented:** the 29 modules above, moved unchanged from `kovan`
  (GitHub #2098, step 1), with their tests. Nothing was rewritten; only paths
  changed. The date helpers `utc_now_iso8601`, `civil_from_days` and
  `hex_lower` moved from `kovan`'s digitiser into `util`.
- **`no_std` in form only:** without the default `std` feature the crate holds
  only `SCOPE`, because every module needs a filesystem or Git.
- ~~**Next (#2098, step 2):** the code review and analysis layer moves into its
  own crate, `kovan-review`, which depends on this one.~~ **Done 2026-12-15:**
  `kovan-review` holds it and depends on this crate.

## Bookkeeping status

> Maintainer sign-off tracker (see the workspace `CLAUDE.md` "Bookkeeping
> pass" command). A crate is **complete** only once the maintainer has
> personally signed off on BOTH axes below.

| Axis | Status |
|---|---|
| Verification & Validation (V&V) — human-reviewed | ❌ Not yet manually checked |
| Human / user interface — human-reviewed | ❌ Not yet manually checked |
