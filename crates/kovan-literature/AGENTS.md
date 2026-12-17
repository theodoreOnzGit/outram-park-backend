# AGENTS.md — kovan-literature

The workspace-root `CLAUDE.md` applies in full; this file adds what is
specific to the literature archive. **`CATALOGUE.md` is the record of every
document**: what it is, its access tier and why, and where its files live.
Read it before adding, moving or citing anything.

## Where the literature lives (since 2026-09-22)

This crate no longer holds PDFs. It keeps each open document's metadata JSON,
extracted Markdown and BibTeX; the documents themselves live in three places:

| Where | What | Tracked here? |
|---|---|---|
| `reactor-literature/` (Git submodule of [`theodoreOnzGit/reactor-literature`](https://github.com/theodoreOnzGit/reactor-literature), public) | `kovan-standard-open-corpus/`: the standard corpus, whose documents' metadata Kovan compiles in (`crates/kovan-notes/src/corpus.rs` `LITERATURE`; the PDFs stay here and open from the checkout), including every document the concept tree (`src/concept_skeleton.toml`) cites. `theodore-open-corpus/`: the maintainer's other open literature, not hardcoded. Each folder's README states every document's licence basis | As a submodule pointer only |
| The private repository `propreitrary-literature-theodore` (maintainer's machine, not a submodule) | Proprietary documents with their extracted text | Never |
| `proprietary/`, `generated/*/proprietary/` | Local, git-ignored proprietary working copies | Never |

Fetch the submodule with `git submodule update --init
crates/kovan-literature/reactor-literature`. A plain clone leaves it an empty
directory, not an error. Since 2026-09-30 any `kovan-cli` command that
resolves the workspace (~~`api-docs`,~~ `affected`, `kloc`~~, `agent-docs-gen`~~;
the struck two removed 2026-12-15, gh:#2120)
fetches it when it is empty (`corpus_repos::ensure_workspace_corpus`; skipped
when `CI` is set).

## Rules

- **The maintainer supplies the corpus and ingests literature manually**
  (2026-10-01). Hardcode the mind map, the standard corpus or annotations here
  only when the maintainer asks; the rules below govern how, once asked.
- **Only documents in `reactor-literature/kovan-standard-open-corpus/` are
  hardcoded into Kovan** (maintainer direction). Adding one means: the PDF and
  its README row there, then its `CorpusLiterature` entry in
  `crates/kovan-notes/src/corpus.rs`, with metadata read from the document itself.
- **The access tier comes from the document's own licence or copyright
  statement**, never from where it is hosted (workspace `DATA_POLICY.md`).
  Nothing without a verified redistribution basis goes into
  `reactor-literature`, which is public: it goes to the private repository.
- **Record every move in `CATALOGUE.md`** with its date, keeping the old
  entry (struck through or annotated), and fix every doc comment that names
  the old path in the same change.
- `reactor-literature/` is excluded from the published crate (`Cargo.toml`
  `exclude`); keep it that way.

## Avoid writing macros (workspace rule, 2026-11-05)

Maintainer direction: macros make code harder to read and review. Do not
write new `macro_rules!` or proc macros in this crate; use functions,
generics, enums and plain `match` arms. Using std and dependency macros
(`vec!`, `format!`, derives) is fine. Full rule: root `CLAUDE.md`, "Avoid
writing macros".
