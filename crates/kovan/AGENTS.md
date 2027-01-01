# AGENTS.md

Guidance for Claude Code (and other AI assistants) working in the `kovan`
crate. The workspace `CLAUDE.md` binds here too; `README.md`, `NOTICE` (the
AGPL boundary) and `DECISIONS.md` hold the crate's own records.

## Behaviour that must not regress (HARD RULE)

**Maintainer direction, 2026-12-14:** "list these tests as things that
should not regress". Each behaviour below is pinned by the tests named. A
change that makes one fail has broken the behaviour: fix the change, never
the test, and never delete, `#[ignore]` or weaken one of these tests. Moving
or renaming one updates this list in the same change.

**Where they run (moved 2026-12-15, #2098).** Tests in a module that moved to
`kovan-notes` (here `corpus_citekeys::`, `standard_corpus::` and
`session::`) run with `cargo test --release -p kovan-notes --lib`; the rest
run with `kovan`'s package as below. The names and behaviour are unchanged.

### Mindmap: an artifact opens its paper, THEN goes to the artifact

Opening an artifact from the Mindmap, by a concept's right-click "linked
artifact" entry or by double-clicking / "Follow" on a hyperlink card to one,
**opens the paper and goes to that artifact** in it. It is **two steps**
(maintainer, 2026-12-14: "open the paper first, and then load the artifact,
make it a two step thing"):

1. the paper opens at once, exactly as a paper link opens it
   (`DigitiseApp::open_paper_then_artifact` → `activate_paper_and_navigate`);
2. on a later frame, once the PDF reader has drawn that paper, the app goes
   to the artifact (`DigitiseApp::load_pending_artifact` →
   `PdfReaderState::go_to_artifact`). It waits while the canvas has not
   drawn, and drops the request if the user has opened another paper or left
   the reader, or if the paper holds no such artifact.

**Why it is pinned.** Until 2026-12-14 the Mindmap dropped the artifact id
(`LinkedArtifact` kept only the citekey, `link_target` built
`LinkTarget::Paper(node.path)`, and `MindmapAction::OpenPaper` carries only a
citekey), so the right paper opened but not at the right artifact. The
artifact id must travel from the map node to the reader:
`LinkedArtifact::artifact`, `LinkTarget::Artifact`,
`MindmapAction::OpenArtifact`, `DigitiseApp::pending_artifact`.

Tests (run with `cargo test --release -p
knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan --lib`):

| Test | Pins |
|---|---|
| `app::tests::a_mindmap_artifact_opens_its_paper_then_goes_to_the_artifact` | the two steps, headless: paper open and no jump before the reader has drawn; the jump to the artifact's page after |
| `app::tests::a_pending_artifact_is_dropped_when_the_user_moves_on_or_it_is_missing` | step two never jumps into another paper, and a missing id leaves the paper open |
| `mindmap::tests::following_a_link_to_an_artifact_asks_for_the_artifact` | a hyperlink card to an artifact asks for the artifact; to a paper, the paper; to a concept, nothing |
| `mindmap::tests::a_relation_from_a_paper_is_offered_on_the_menu_not_drawn_as_a_card` | a linked artifact on a concept's menu keeps its artifact id and opens the artifact |
| `app::pdf_reader::tests::an_artifact_jump_before_the_canvas_is_ready_is_deferred` | the reader's own deferral of a jump until its canvas can satisfy it (2026-09-22) |

### Mindmap: a link to a standard-corpus document opens its PDF

A Mindmap link, relation or artifact link to a **standard-corpus** document
(the NJOY2016 manual, `la-ur-17-20093`) opens that document's PDF from the
corpus checkout as its notes paper, **whether or not the notes paper is
filed yet** (`DigitiseApp::open_paper_or_corpus_document`).

**Why it is pinned.** Maintainer, 2026-12-14: "the BNL formats manual works
well, but not the NJOY manual". The map names a corpus document by its
corpus id and asked for a library paper of that key; in a folder where the
notes paper had not been filed, that failed with "no paper with citekey
\"la-ur-17-20093\" in this library". Library papers (the BNL manual) never
took that path, so only corpus documents broke.

| Test | Pins |
|---|---|
| `app::tests::a_mindmap_link_to_a_standard_corpus_document_opens_its_pdf` | first open (notes paper not filed) and second open land on the corpus PDF in the reader; an artifact link into a corpus document takes the same first step |

### Standard-corpus documents: one citekey, every other name an alias

Every standard-corpus document has **one citekey**, hardcoded in
`../kovan-notes/src/corpus_citekeys.rs` (maintainer, 2026-12-14: "I want all standard
corpus papers aliased properly so this problem doesn't re-occur. We will use
citekeys consistently and alias them to the id"; "This list ought to be
hardcoded"). It is kovan's ingest rule (`kovan_literature::citekey_for`) on
the entry's compiled metadata, with the `a`, `b`, … clash suffix. Its corpus
id and the key ingest generates from its PDF are **aliases**, and every
lookup resolves through `corpus_citekeys::resolve`. New notes papers are
filed under the citekey; **existing files are never renamed** (maintainer:
"Leave files, resolve by alias").

- **Never change a citekey in that table**: it renames the document for
  every user. If an entry's metadata is corrected, keep the citekey and list
  it in `every_citekey_follows_kovans_rule`'s `EXCEPTIONS`.
- **A new corpus entry needs its row** in the same change
  (`every_corpus_document_has_one_row` fails otherwise).

**Why it is pinned.** The NJOY2016 manual had three unconnected names: the
corpus id `la-ur-17-20093`, the notes paper filed under it, and
`2022laur1720093`, the library paper ingested from the same PDF before it
moved into the standard corpus (2026-10-07), which holds the maintainer's
NJOY annotations and relations. That paper's recorded PDF no longer existed,
so its annotations opened with no PDF.

| Test | Pins |
|---|---|
| `corpus_citekeys::tests::every_corpus_document_has_one_row` | every corpus entry has a hardcoded citekey |
| `corpus_citekeys::tests::every_name_names_one_document` | no citekey, corpus id or alias names two documents; every citekey is valid |
| `corpus_citekeys::tests::every_citekey_follows_kovans_rule` | the citekeys are kovan's ingest rule, so they match the library's style |
| `corpus_citekeys::tests::the_njoy_manual_resolves_from_all_three_names` | `macfarlane2019njoy`, `la-ur-17-20093` and `2022laur1720093` are the NJOY manual |
| `app::tests::every_name_of_a_standard_corpus_document_opens_its_pdf` | each name opens the corpus PDF; an alias-named library paper whose PDF moved opens (with its annotations) on the corpus PDF |
| `standard_corpus::tests::a_paper_filed_under_an_alias_is_reused` | opening a corpus document reuses a paper filed under an alias, never a duplicate |
| `standard_corpus::tests::a_paper_named_by_an_alias_finds_the_corpus_pdf_when_its_own_is_gone` | the PDF fallback, and that a paper no corpus name matches gets none |

### PDF reader: an unsaved annotation can be linked to the mindmap

Right-clicking a note that is still only on the canvas (not yet saved into
the paper) offers **"Add connection…"**: it saves the reader's notes into
the paper, then opens the connection picker on the artifact **that** note
became (`PdfReaderState::save_then_connect`). With no paper open it is
disabled and says to open or ingest the paper first.

**Why it is pinned.** GitHub #2057 (maintainer, 2026-12-06: "PDF
annotations in kovan can no longer link to the mindmap"): an unsaved box's
menu offered only Edit and Delete; "Add connection…" existed only on a saved
artifact's menu, and nothing said the note had to be saved first.

| Test | Pins |
|---|---|
| `app::pdf_reader::tests::an_unsaved_annotation_is_saved_then_connected` | the chosen note (not another on the page) is saved and the picker opens on it; with no paper nothing is connected |

### Notes are never overwritten by a stale copy (GitHub #777)

A paper's notes Markdown is never written over a change the writer did not
see. On 2026-10-02 a save wrote a paper's notes without the annotation the
file held, recovered by hand from git.

- `PaperSession::save_document` refuses with `SessionError::ChangedOnDisk`,
  writing nothing, when the file no longer holds what the session last read
  or wrote (a git reset or pull, another writer). Reopen, or `reload`, to
  save again.
- ~~Anything that edits the open paper's file through its own session
  (adding, editing or deleting a connection, deleting an artifact) goes
  through `synced_write` in `app/pdf_reader.rs` or the same order: save the
  open session first, write, reload it after.~~ **CORRECTED 2026-12-15
  (#2095):** `synced_write` is gone. Anything that edits the open paper's
  file (a connection, an artifact delete, a concept rename) goes through
  the one writer with the open session passed in (`*_with_session`,
  `research_store::run_with_session`): the session's document is the
  paper's current text, and the writer updates it, so its unsaved edits are
  kept and its next save sees the new file.
- Opening a paper whose PDF is missing closes the reader
  (`PdfReaderState::close`) instead of leaving the previous paper's PDF and
  unsaved notes on screen, and never rewrites the paper's notes.

| Test | Pins |
|---|---|
| `session::tests::a_save_never_overwrites_a_change_made_on_disk` | a stale buffer is refused and the change on disk survives; after a reload it saves |
| `app::pdf_reader::tests::a_connection_change_keeps_the_open_session_in_step` | ~~the open session is saved before and reloaded after a connection write~~ (CORRECTED 2026-12-15: a real connection add through the writer updates the open session), so its next save keeps the back-link |
| `app::tests::a_paper_with_a_missing_pdf_closes_the_reader_and_keeps_its_notes` | the previous PDF does not stay open, and the notes with their annotation are untouched |

### Picker windows and the Page context panel keep their size

The search-and-pick windows (`mindmap::picker_window`: "Add connection…"
and "Connections" in the PDF reader, "Add hyperlink" and "Add literature"
in the mindmap) open at their 520 pt default whatever the names in their
lists. Their rows wrap, so a long id, path or title never sets the window's
width. They can be dragged down to their 200 pt minimum by either edge: the
list's floor is one row (`picker_list_height`) and the PDF reader's lists
set `min_scrolled_height(0)`. The rows above the PDF page wrap
(`ui.horizontal_wrapped`), so in a half-screen window the "Page context"
panel stays on screen while a block is edited.

**Why it is pinned.** Maintainer reports, 2026-12-06 to 12-11: the "Add
connection…" popup "expands to fill the whole screen" (GitHub #2059); it
"won't shrink by drag" (#2076); the Page context panel "keeps growing" in a
half-screen window, and typed text slid out of view (#2058).

| Test | Pins |
|---|---|
| `app::pdf_reader::tests::the_connection_windows_fit_a_narrow_screen_with_long_text` | "Add connection…" and "Connections" fit a 400 pt screen with a long source and node (#2059) |
| `mindmap::tests::the_mindmap_picker_windows_keep_their_size_with_long_names` | "Add hyperlink" and "Add literature" stay 520 pt wide in a 1600 pt screen with a long topic and citekey listed; 1159 pt when the rows do not wrap (#2059) |
| `app::pdf_reader::tests::the_add_connection_window_shrinks_by_either_edge` | dragging the bottom or top edge 240 pt reaches the 200 pt minimum; 243 pt before (#2076) |
| `app::pdf_reader::tests::the_page_context_panel_stays_inside_a_half_screen_window_while_editing` | the panel's right edge stays inside an 800, 960 or 1920 pt window while a block is edited; 910 pt in an 800 pt window before (#2058) |

## KOVAN UI/UX Engineering Rules (HARD RULE, 2026-12-16)

**Maintainer handover, 2026-12-16 (#2125, "KOVAN 2027 — Craft Report UI/UX
Refinement").** These rules govern all future KOVAN desktop and web
interface work. Their full text, with the type scale, is the workspace GUI
style guide in [`crates/bugis/AGENTS.md`](../bugis/AGENTS.md), and the
sizes are code in `bugis::style` (maintainer, same day: "the style guide
should be hardcoded in BUGIS, and every gui crate should use BUGIS").
kovan reaches them as `app::theme::…`, re-exports of `bugis::style`.

1. **Human-first design.** KOVAN optimises for the researcher's cognitive
   load: organise pages around researcher activities, not modules. Every UI
   change names the researcher's goal, the information needed, the next
   natural action, and the interactions it removes. Never remove a
   scientific capability to simplify the interface.
2. **Readability is mandatory.** Shared semantic typography only (page
   heading 26, section 20, navigation 18, stage tabs 16, questions and card
   titles 17.5, research content, labels, inputs and buttons 16, supporting
   14, metadata 13). No tiny text for density.
3. **Consistent controls.** Sizes, button heights (40 pt), padding,
   spacing, selected states, dialog sizes and form fields from the shared
   theme, not per-view styling.
4. **Research content has priority.** Controls support reading, reasoning,
   annotation, evidence linking and scientific communication without
   dominating them.
5. **Minimise unnecessary interaction.** Direct actions (Supports /
   Contradicts, not a generic Add); no cycling buttons, redundant dialogs or
   needless navigation. **Destructive operations keep an explicit
   confirmation.**
6. **Navigation preserves context.** Switching views never silently
   discards active PDFs, report editing sessions, unsaved annotations,
   research context or navigation history. Extend `View`, `Group`,
   `LastPages` and `nav`; never add a parallel router.
7. **Responsive layouts.** Usable at every window size and scale; text
   wraps; dialogs do not expand uncontrollably (see the picker-window tests
   above); nothing clips or overlaps.
8. **Desktop/web consistency.** Shared interaction principles and research
   semantics; scientific logic lives in `kovan-core` / `kovan-notes`, never
   in a front end.
9. **UI responsiveness.** No synchronous filesystem, Git, PDF or indexing
   work in a render callback; reuse the caches and workers, show progress.
10. **Visual verification.** Check default scale, 150 %, small windows,
    long labels and titles, empty and populated states, wrapping, button
    reach and navigation. Compiling is not proof; report when screenshots or
    interactive checks could not be made.
11. **No research-data changes for cosmetic work.** Typography, navigation
    and layout never change schemas, artifact identities, provenance or
    relationship semantics; authored data changes only through
    `ResearchCommand`.
12. **Cross-platform fonts, icons and control accessibility** (maintainer,
    2026-12-16, "KOVAN 2027 — Storyline Button and Icon UI Fix"):
    Essential KOVAN controls must use consistently rendered, recognizable
    icons. Reuse shared font and symbol resources from BUGIS instead of
    introducing application-specific font dependencies or relying on
    system-installed fonts. Icon-only controls require descriptive
    tooltips, adequate click targets and clear interaction states. Verify
    rendering on Windows, KDE Plasma/Wayland and WASM where applicable.
    Preserve existing keyboard accessibility and research workflows.
    In code: `theme::install_fonts` once per context (the app does it
    beside `Theme::apply`), `theme::icon_button(ui, Icon::…, tooltip)` for
    an icon-only control, `theme::grip` for a drag handle; never a bare
    symbol in `small_button`. egui draws only the fonts it is given, so a
    glyph missing from them is a box on every platform: add the glyph to
    `bugis::style::Icon`, where `icons_render_after_install` checks it.
13. **Text wraps and editing starts where the researcher clicks**
    (maintainer, 2026-12-16, Craft Narrative storyline fix). Research text
    (headings, bullet points, subnodes, answers) wraps within its card or
    column and the card grows downwards; it is never clipped sideways, and
    indentation, drag handles and action controls stay reachable. A click
    on existing text enters editing with the caret **where the click
    landed**; never select all text on focus or click (normal selection
    shortcuts, double-click and drag-select stay egui's). An entry the
    researcher has just created empty takes the keyboard focus at once.
    In code: a multi-line `TextEdit` with a **stable, place-specific id**
    (the same item drawn twice needs two ids, or a keystroke lands in
    both: `craft_report::heading_id`), no `select_all`/`CCursorRange`
    on focus, `request_focus` only for a just-created entry, and save on
    focus loss through `ResearchCommand` as before. Pinned by
    `a_click_places_the_caret_and_selects_nothing`,
    `a_new_empty_node_takes_the_keyboard_focus` and
    `a_long_heading_wraps_inside_its_card`.
14. **Contextual recovery actions** (maintainer, 2026-12-16, #2131):
    When KOVAN identifies a recoverable condition that prevents the
    researcher from completing their current task, offer the corrective
    action directly where the condition is displayed whenever practical
    (e.g. Page context's **Ingest PDF** for a PDF that is not a paper yet).
15. **Editable research titles** (#2131): Researchers should be able to
    rename user-authored reports without recreating them. Display-title
    changes must preserve stable identities, content, relationships and
    provenance (`ReportCommand::Retitle`: the header's title only; the
    slug and folder never change).
16. **Context-preserving research navigation** (#2131): Links and
    navigation actions between research workflows must preserve the
    active research context. When navigating to a specific artifact or
    narrative node, select the intended target automatically rather than
    requiring the researcher to locate it again (by its stable id, never
    its title or position), and write nothing.

## Styles go through BUGIS (HARD RULE)

**Maintainer, 2026-12-28:** "the styles should go through bugis. please make
it hard rule in kovan AGENTS md".

All styling in kovan comes from [`bugis`](../bugis/AGENTS.md): colours from
`bugis::Theme` and `bugis::palette`, text sizes, spacing and controls from
`bugis::style`. In new or changed view code:

- No literal `Color32`, `FontId`, font size, button height, stroke or
  spacing value at a call site.
- No local style override (`visuals_mut`, `style_mut`, `spacing_mut`).
- If the style needed does not exist, add a named role or helper to
  `bugis::style` in the same change and call that. Reading a theme colour
  from `ui.visuals()` (for example `error_fg_color`) is fine.

kovan's artifact accent colours in `app::theme`, built from
`bugis::palette`, stay where they are.

Older code does not all comply yet (search `src/` for `Color32::`,
`FontId::`, `style_mut`, `visuals_mut`). Move a site to `bugis` when you
change that code; kovan-reviewed functions still need the maintainer's
confirmation first.

## Files and folders are chosen with a file picker (HARD RULE)

**Maintainer direction, 2026-10-05. Binds `dhoby-ghaut`, `kovan` and `dover`.**
Whenever the program needs the user to open, save or choose a file or a
folder (an ENDF library, a kovan root, a recipe or input deck, an export
folder, an image, a PDF), it offers a **file picker**: `egui-file-dialog` in
the egui apps (the workspace dependency; one shared `FileDialog` routed by
what asked for it, as `kovan/src/app/mod.rs` `FileDialogTarget` and
`dhoby-ghaut/src/bin/dhoby-ghaut/app.rs` `Pick` do), a file-path argument in
a CLI. A typed path box is never the only way in; the picker opens where the
current value is. Show the chosen path as text so the user can see it.

**Why.** A typed path is error-prone and undiscoverable: the user has to know
the exact folder and spell it. The maintainer asked for pickers everywhere
after the workbench's first build had typed ENDF and kovan-root fields.

**Status in kovan (checked 2026-10-05).** The two typed path fields found,
the setup folder (`src/app/setup.rs`) and the digitiser image path
(`src/app/mod.rs`), both already have a "Browse…" picker beside them.

## Resolve paths with `dunce::canonicalize`, never the std one (HARD RULE, #834)

**Maintainer direction, 2026-10-11.** In this crate write
`dunce::canonicalize(p)`, never `std::fs::canonicalize(p)` or
`p.canonicalize()`. On Linux and macOS the two are the same call. On Windows
the std one returns `\\?\C:\...`; handed to `cargo` and `rust-analyzer`, that
form made the index skip 17 of 48 crates. One spelling everywhere also keeps
path comparisons matching, so do not mix the two.

- The one deliberate std call is in the test
  `a_verbatim_prefix_is_removed_for_a_child_process`
  (`../kovan-review/src/commands/index_control.rs`), which shows the form being removed.
- **Scope: on Windows, local drives only.** A network share keeps its `\\?\`
  prefix under dunce and is not supported (`README.md`, "Windows: local
  drives only, not network shares").

## Zotero import/export acts only on paths the user names (data policy, #747)

`kovan-cli zotero` (GitHub #752; `src/commands/zotero.rs` over
`../kovan-notes/src/zotero/`) imports a Zotero data folder or file into a Kovan folder and
exports to every ported Zotero format. Command reference and the import
layout: `README.md`, "`zotero` — Zotero import and export".

- **A Zotero library is the user's own data.** Never read one on your own
  initiative (the opt-in test reads only `KOVAN_ZOTERO_DATA_DIR`, set by the
  user). Never import into, or export to, this repository or
  `reactor-literature`: the command refuses both unless
  `--allow-inside-repo` is passed, and an agent does not pass it.
- **Schemas never break** (maintainer rule, #747): the import writes the
  existing formats through the existing code, adds one file per paper
  (`<citekey>.kovan-document.json`), appends to the bibliography and never
  overwrites. `tests/zotero_cli.rs` holds the proof (a folder written
  before the change stays byte-identical); keep it passing.
- **Translators are listed from `Translator::ALL`.** Never match on
  translator variants in the CLI, so a newly ported translator needs no CLI
  change.

## Avoid writing macros (workspace rule, 2026-11-05)

Maintainer direction: macros make code harder to read and review. Do not
write new `macro_rules!` or proc macros in this crate; use functions,
generics, enums and plain `match` arms. Using std and dependency macros
(`vec!`, `format!`, derives) is fine. Full rule: root `CLAUDE.md`, "Avoid
writing macros".
