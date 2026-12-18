# kovan-web (web-kovan)

**KOVAN-WEB**: **K**nowledge **O**riented **V**&V **A**nalysis for
**N**uclear **S**ciences, on the **Web**. The kovan family's name (`docs/ecosystem-naming.md`)
with the place it runs.

> **On crates.io (2026-10-07):** the KOVAN app is published as
> `knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan`, its backronym
> spelled out (`kovan` on crates.io is an unrelated crate). Install it with
> `cargo install knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan`;
> the binaries are still `kovan`, `kovan-cli` and `kovan-tui`, and the library
> is still `kovan`.

> ⚠️ **Research, education and V&V only.** Not for nuclear facility operation,
> reactor control, licensing, safety-critical decisions or emergency response.
> See the workspace `RESPONSIBLE_USE.md`.

**Knowledge it makes studyable.** This is the window through which the
workspace's code can be studied and challenged from a browser, including a
phone: every crate, module and function on one map, each function's source
at the commit the site was built from, the functions that call it and the
tests that reach it, and whether a human has reviewed it. "Blocked by N
functions underneath" makes visible which reviewed code still rests on
unreviewed code. It holds no physics of its own; it presents the review
record that the other crates accumulate.

## Knowledge in this crate

See the workspace [vision](../../VISION.md).

| Knowledge artifact | In this crate |
|---|---|
| Scientific literature | None. `src/ui/camera.rs` ports small pieces of `dhoby_ghaut::web_demo` within this workspace, with the citation (`AGENTS.md`). |
| Mathematical equations | None. |
| Source code | `src/model.rs` (the pure view model), `src/data.rs` (`data::Store`, background loading), `src/search.rs`, `src/syntax.rs` (syntax colours without a language server, #857), `src/platform.rs`, `src/ui/` (`canvas`, `camera`, `bar`, `ivv`, `source`, `syntax_ui`). |
| Interactive simulations | The Code Review UI itself, published at `code-review/` on the workspace's GitHub Pages site (<https://theodoreonzgit.github.io/outram-park-backend/>), and native through `examples/web.rs`. Not a physics simulation. |
| Visualisations | The code map, crate tree and module call-ring views, drawn live from the data folder; no committed images. |
| Verification and validation evidence | Unit tests on the pure model, data, search, syntax and UI helpers (`#[test]`s in `src/`); checked by screenshots in headless Chromium at desktop and phone width (Status, below). No V&V document. |
| Human reviews and corrections | 0 functions carry a kovan human-review stamp. No entry in `docs/human-corrections-to-ai-work.md`. Struck-through corrections in this README record `Mode::Desktop` and the stamp dialog becoming real (2026-10-10, #820, #770). |

Everything here is an unreviewed AI draft; the only evidence is unit tests
and screenshot checks.

## Scope

The **read-only Code Review UI** (GitHub #735, #736, #738), and since
2026-12-17 a ~~read-only~~ **research library** page (#2133, below; it edits mind-map links and exports since 2026-12-18), written once in
egui so that it runs in the browser (wasm32, published on GitHub Pages at
`code-review/`) and natively, and so that desktop kovan can later embed the
same UI with stamping added (#740). It answers one question: **what is in
this workspace, how far has each part been reviewed, and what must be
reviewed first?**

- **Code map:** every crate in its topic box (`kovan_common::code_map`, the
  same model and layout as `kovan-cli code-map`). ▸ on a crate card shows
  its top-level modules in place.
- **Crate view:** the crate's whole module tree (one card per source file,
  following `mod` declarations; examples as their own group). No functions
  here: a module card shows its path, maturity and function count.
  Module-to-module calls are drawn faintly and lit for the selected module.
- **Module view:** the module's functions on a ring around it. ▸ unfolds a
  function's callees and ◂ its callers, level by level; a function already
  on screen is drawn once. Since #867 (2026-10-14) every card unfolds both
  ways, and the callers include the **tests** that call the function (unit
  tests under `#[cfg(test)]` and integration tests under `tests/`), on cards
  reading "test"; ▸ on a test shows what it exercises. A deep link to a
  test (`code-review/#<test fn id>`) puts it on its module's ring even while
  "Show test functions" is off. Cards show stamp state (unreviewed, valid,
  stale) and maturity. The side panel lists the functions as rustdoc does,
  with "API ↗" where the site has the rustdoc page.
- **Review bar:** the selected function's stamp state, maturity and "blocked
  by N functions underneath" (callees without a valid stamp, as links).
  Stamp and Needs fix are desktop-only and shown disabled.
- **Source panel:** the function's lines, fetched from the repository at the
  commit the site was built from; pop-out to a new tab on a deep link
  (`code-review/#<function id>`); a full-screen sheet on a phone.
- **Search bar:** crates, modules and functions by name and path fragments.
- **Back to the site (web only, 2026-10-07):** two big buttons at the top of
  the side panel, "Go back to JavaScript map" (`code-map/#<crate>` on the
  crate on screen) and "Go to homepage". The JavaScript map's details panel
  has the way in: a big "Go to Code Review map" button that opens
  `code-review/#crate=<crate>` for the selected crate, or the map with none.

- **Research library (#2133, 2026-12-17):** a second page, chosen by the
  tab row at the top ("Code review" / "Research library"). **Open library
  ZIP…** takes a ZIP exported by desktop kovan (`kovan-cli export-zip`),
  read in the tab (nothing is uploaded) and checked by
  `kovan_core::archive::read_zip` (safe names, size caps, every SHA-256
  against the manifest). The concept tree (topics and projects) is the
  side panel; a concept lists its papers, and a paper shows its notes.
  ~~Read-only: edits through `ResearchCommand` and exporting a ZIP back are
  #2133 step 3.~~ **CHANGED 2026-12-18 (#2133 step 3):** a concept or a
  paper page lists its **mind-map links** (open the other end, or
  **Remove**) and links it to another concept or paper (**Link to**,
  searched by name). The edits go through `kovan_core::command::apply` with
  the desktop's `ResearchCommand::Link`, into the tab's copy of the
  library. **Export ZIP…** downloads the edited library
  (`<name>-edited.zip`). Its manifest marks each file against the desktop
  export it came from (`kovan_core::interop::edited_manifest`), so the
  desktop's Import ZIP takes the edits with its three-way re-import. The listing is `kovan_core::library::Listing`, pinned to
  the desktop index by `kovan-notes`' test
  `a_zip_lists_the_same_concepts_and_papers_as_the_desktop`. Notes are
  shown as headings and wrapped text, not full Markdown.

~~`Mode::Desktop` is reserved and **not implemented**.~~ **CORRECTED
2026-10-10** (#820): `Mode::Desktop` is the same UI inside desktop kovan's
Code Review tab. Stamp and Needs fix are enabled there and handed to
desktop kovan as a `ui::HostRequest`; ~~the stamp dialog itself is not
written yet (a placeholder window, #740, #770).~~ **CORRECTED 2026-10-10**
(#770): desktop kovan answers it with its stamp dialog (set up or pick a
signing key, the review wizard with the derived rung, sign and write
`review.md`, or a needs-fix), then pushes the states from `review.md` back
with `CodeReview::set_stamps`. Desktop review mode (#770) reads the
selection with `CodeReview::selected_function` and moves the map along a
review walk with `CodeReview::open_function_later`.

## Status

**AI draft (maturity 1), 2026-10-06.** Builds for wasm32 and natively; the
pure model has unit tests; checked by screenshots in headless Chromium at
desktop and phone width. Not reviewed by a human. Known gaps are in
~~`CLAUDE.md`~~ [`AGENTS.md`](AGENTS.md), "Known gaps" (the crate's rules
moved there; `CLAUDE.md` is now a pointer).

## Running it

```text
crates/kovan-web/web/data.sh <out>/data        # code map + call graph (partitioned rust-analyzer scip, ~12 GiB peak; was ~16 GiB monolithic)
bash crates/kovan-web/web/build.sh <out>       # the wasm page
python3 -m http.server -d <out> 8000
cargo run -p kovan-web --example web --release -- --data <out>/data --workspace .
```

## Licence

AGPL-3.0-only, like ~~the rest of the kovan front ends~~ all of kovan since
2026-10-07 (see `NOTICE`).

## Bookkeeping status

> Maintainer sign-off tracker (see the workspace `CLAUDE.md` "Bookkeeping
> pass" command). A crate is **complete** only once the maintainer has
> personally signed off on BOTH axes below.

| Axis | Status |
|---|---|
| Verification & Validation (V&V) — human-reviewed | ❌ Not yet manually checked |
| Human / user interface — human-reviewed | ❌ Not yet manually checked |

**Status: INCOMPLETE** until both axes are manually checked and cleared by the maintainer.
