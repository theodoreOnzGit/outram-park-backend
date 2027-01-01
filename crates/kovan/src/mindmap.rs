//! The interactive mindmap (§8, §9, `op-9vo6.21`) — the primary home view,
//! built on the working collection model (`op-9vo6.7`/`.8`) rather than
//! before it, per §45's explicit non-goal: "fancy mindmap physics before
//! the underlying model works."
//!
//! # Rendering: our own scroll-area canvas (GitHub issue #243)
//!
//! ~~Rendering: `egui_graphs`, not a hand-rolled painter (op-jvjc).~~
//! **CHANGED 2026-09-22 (maintainer direction, epic #241).** From op-jvjc
//! until then, pan, zoom, dragging, selection and a force-directed
//! (`FruchtermanReingold`) layout were the `egui_graphs` crate's job. It was
//! removed because every node is to become a widget card (#244) with its own
//! menus, which a graph widget that owns the drawing and reports no
//! right-clicks cannot host, and because the maintainer asked for the same
//! pan/zoom controls as `htgr_sim_v1`'s plant view.
//!
//! The page now draws the drill-in star itself: the current concept at the
//! centre and its sub-concepts on a ring around it, placed by
//! [`crate::mindmap_view::star_layout`] so no two cards overlap and nothing
//! drifts. (On the standard corpus's root, since 2026-10-14, the 19 IAEA
//! issues sit in rows of six, seven and six beneath the centre instead, in
//! the IAEA Milestones icon chart's positions: `auto_layout`.) ~~Directly classified papers were ring cards too~~ — since #244
//! papers are not cards: each concept card shows a citation count, its
//! citations drop down on hover, and its right-click menu opens them (#245).
//! A ▸ on a ring card fans its own sub-concepts outward without moving the
//! centre, and dragging any card but the centre pins it there for that star,
//! until "Unpin" or "Reset nodes" (#246; the button was "Unpin all" until
//! the maintainer renamed it, 2026-09-22). It sits on a two-axis `ScrollArea`
//! (drag or scroll to pan) whose canvas stops 25 % of the map's own size past
//! each edge, plus half a viewport width sideways
//! ([`crate::mindmap_view::CanvasLayout`]); −, +, Fit, 100 % and
//! Re-centre buttons and Ctrl + scroll set the zoom, which redraws the cards
//! at scale (text included) and keeps the middle of the view fixed. Moving to
//! another concept re-centres. **KOVAN stays the sole data model:** the star
//! is rebuilt from [`KnowledgeIndex`] every frame and never persisted.
//!
//! Dragging a card went with `egui_graphs` and came back as drag-to-pin in
//! #246, the same day. Since 2026-12-17 a user concept card dropped on
//! another concept of the same kind moves under it, after a confirmation
//! ([`DropMove`], [`drop_allowed`]), through the same
//! [`crate::concept_ops`] Move as the right-click "Move…".
//! The purple parent card ("↑ up one level") is a drop target as well,
//! when the parent is a topic or project ([`parent_drop_kind`]): a concept
//! dropped on it moves up under the parent, by the same confirmation and
//! Move; a click on it still navigates up.
//!
//! # Scope: what this step implements, and what it defers
//!
//! §8's right-click menu lists six actions: Open, Add subtopic, Rename,
//! Add literature, Move, Merge, Delete/Reclassify. This pass implements
//! **Open** (drill in — now a node double-click, handled through
//! `egui_graphs::GraphChange::NodeDoubleClicked`) and **Add subtopic** (a
//! plain, additive [`EntityConfig::topic`]/[`EntityConfig::project`] write,
//! already exhaustively tested by `op-9vo6.6`). **Rename**, **Move**,
//! **Merge** and **Delete/Reclassify** are not implemented and do not
//! appear in the menu — §40 requires those to be transactional and to
//! "never silently orphan or delete knowledge," which for Move/Merge/
//! Delete means rewriting every affected paper's classification and every
//! `[[...]]` reference atomically. That is real, separate work, not
//! something to rush through here; a menu item that does nothing (or
//! something unsafe) is worse than a menu item that doesn't exist yet.
//! "Add literature" is `op-9vo6.9`'s ingestion flow, already reachable
//! from the Wiki view — this menu does not duplicate it.
//!
//! **Add-subtopic trigger.** Since #245 every card has its own right-click
//! menu, whose "Add subtopic here…" goes under **that** card's concept; a
//! right-click on the empty canvas adds under [`MindmapState::current`]. The
//! history below is kept as written:
//!
//! ~~**Add-subtopic trigger changed with the `egui_graphs` swap.**~~
//! `egui_graphs::GraphChange` (checked directly against its 0.32.0
//! source, not assumed) has no secondary-click/right-click variant at all —
//! only click, double-click, selection, drag and hover. The old per-node
//! "right-click a node to add a subtopic under it" gesture has no
//! equivalent through that event stream. The fallback used here is a
//! **whole-canvas** right-click, read off the raw
//! `egui_graphs::GraphViewResponse::response` (the ordinary
//! `egui::Response` for the widget's whole area, still available
//! underneath), which always targets [`MindmapState::current`] — the
//! collection currently drilled into — rather than whichever node happens
//! to be under the pointer. This is a disclosed, deliberate scope
//! reduction: the feature (add a subtopic under the current collection)
//! is preserved; the trigger widens from "any node" to "the canvas," and
//! the old "Open" menu item (which only ever duplicated a double-click) is
//! dropped since it is exactly what the fallback's `target` already made a
//! no-op.
//!
//! GUI state (selection, the context menu) lives only in [`MindmapState`],
//! in memory — never in artifact TOML (§21). It is not yet persisted to
//! `.kovan/` across sessions; if that is wanted later, `.kovan/` is the
//! sanctioned location per §21, never artifact TOML.
//!
//! # Android/Termux portability
//!
//! Everything in this file that touches `eframe`/`egui` is
//! gated behind `#[cfg(all(feature = "gui", not(target_os = "android")))]`, matching the pattern
//! `crate::digitiser::mod::gui` already uses. [`LiteratureCard`],
//! [`literature_card`], `bib_display`, `extract_summary` and
//! `create_subtopic` have no GUI dependency and stay unconditional, so a
//! headless (Android/Termux, `kovan-cli`/`kovan-tui`) build of this crate
//! can still use them.

use crate::entity::EntityFiles as _;
use crate::artifact::ArtifactKind;
use crate::entity::{EntityConfig, EntityKind};
use crate::graph::{self, EdgeKind, KnowledgeGraph};
use crate::index::KnowledgeIndex;
use crate::index::PaperEntry;
use crate::research_record::ResearchRecordIndex;
use crate::root::KovanRoot;
use crate::session::PaperSession;

#[cfg(all(feature = "gui", not(target_os = "android")))]
use eframe::egui;

/// What the mindmap wants the caller to do next.
#[cfg(all(feature = "gui", not(target_os = "android")))]
pub enum MindmapAction {
    /// A paper node was double-clicked — the caller should open its
    /// Research workspace (`op-9vo6.10`'s `PaperSession`), once that
    /// navigation exists.
    OpenPaper(String),
    /// An ARTIFACT inside a paper was chosen (a linked artifact on a
    /// concept's menu, or a hyperlink card to one): the caller opens the
    /// paper and then, as a second step once the reader has drawn it, goes
    /// to the artifact (`DigitiseApp::open_paper_then_artifact`). Before
    /// 2026-12-14 the artifact id was dropped here and only the paper
    /// opened; kovan's `AGENTS.md` pins the behaviour.
    OpenArtifact {
        /// The paper that holds the artifact.
        citekey: String,
        /// The artifact's `[kovan] id`.
        artifact: String,
    },
    /// A standard-corpus citation's "Open" was chosen: the caller opens
    /// that corpus document (its notes paper, filed on first open) by its
    /// corpus id (2026-09-30).
    OpenCorpusLiterature(String),
    /// "Sort into…" was chosen on a citation — the caller should open the
    /// shared sort-a-paper flow for this citekey (`op-j3ib`). The Mindmap
    /// does not own that dialog: the Wiki, the Mindmap and the PDF reader
    /// all reach the same one, so it lives with the app.
    SortPaper(String),
    /// A subtopic was created — the caller should rebuild the shared
    /// `KnowledgeIndex` before the next frame, or the new node is on disk
    /// and absent from every view until the folder is reopened.
    KnowledgeChanged,
    /// Something needing a Kovan folder was asked for while none is open —
    /// A code review listed on a concept's menu was chosen (GitHub #844):
    /// the caller opens Code Review on the mounted code repository at
    /// `repo_dir`, at `entry` (`path/to/file.rs::qual`).
    OpenCodeReview {
        repo_dir: std::path::PathBuf,
        entry: String,
    },
    /// Something needing a Kovan folder was asked for while none is open —
    /// the caller should open the setup dialog (maintainer, 2026-09-22).
    ///
    /// The map draws the built-in corpus with no folder at all (#247), so
    /// "no folder open" is the **ordinary** first-run state here, not an
    /// error. An action that needs somewhere to write therefore has to say
    /// so and offer the way out, rather than vanishing from the menu.
    OpenSetup,
    /// A standalone equation was chosen (a connection to it on a concept's
    /// menu, or a hyperlink card to it; 2026-12-21): the caller shows the
    /// Mindmap with that equation open in the editor
    /// ([`MindmapState::open_equation`]).
    OpenEquation(String),
    /// "Add website/BibTeX here…" on a concept's menu (maintainer, 2026-12-28):
    /// the caller opens Ingest Website, and files what is saved there under
    /// `concept` ([`file_under`]).
    IngestWebsite {
        /// The concept path to file under.
        concept: String,
        /// Whether that concept is a project, not a topic.
        project: bool,
    },
}

/// File the library paper `citekey` under the concept path `concept`, in its
/// projects when `as_project`, else its topics. Filing it takes it out of
/// the unsorted inbox.
pub(crate) fn file_under(root: &KovanRoot, citekey: &str, concept: &str, as_project: bool) -> Result<(), String> {
    let dir = root.paper_dir(citekey);
    let mut config = match EntityConfig::load(&dir) {
        Ok(c) => c,
        Err(e) => return Err(format!("could not read {citekey:?}: {e}")),
    };
    let list = if as_project { &mut config.classification.projects } else { &mut config.classification.topics };
    if !list.iter().any(|p| p == concept) {
        list.push(concept.to_string());
    }
    config.classification.topics.retain(|t| t != crate::entity::UNSORTED);
    match config.save(&dir) {
        Ok(()) => Ok(()),
        Err(e) => Err(format!("could not file it: {e}")),
    }
}

/// One paper's mindmap/literature card (§9). Author/year is a **display
/// label formatted from the BibTeX entry** — never the paper's `id`, which
/// stays the citekey (§7's amendment; §9 restates this explicitly).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiteratureCard {
    pub title_or_citekey: String,
    pub author_year: String,
    pub topics: Vec<String>,
    pub projects: Vec<String>,
    pub note_count: usize,
    pub formula_count: usize,
    pub table_count: usize,
    pub graph_count: usize,
    pub citation_count: usize,
    pub backlink_count: usize,
    /// The researcher-written `## Summary` section, if any. Never a
    /// publisher abstract — §9: abstract prose may be copyright-protected,
    /// so this reads only what a human wrote, never anything auto-committed
    /// from the source document.
    pub summary: String,
}

/// Build a paper's literature card from its index entry, bibliography
/// record, and its own Markdown (for artifact counts and its `## Summary`).
pub fn literature_card(
    root: &KovanRoot,
    index: &KnowledgeIndex,
    graph: &KnowledgeGraph,
    citekey: &str,
) -> LiteratureCard {
    let mut card = LiteratureCard::default();
    if let Some(paper) = index.papers.iter().find(|p| p.citekey == citekey) {
        card.topics = paper.topics.clone();
        card.projects = paper.projects.clone();
    }

    let (title, author_year) = bib_display(root, citekey);
    card.title_or_citekey = title;
    card.author_year = author_year;

    if let Ok(session) = PaperSession::open(root, citekey) {
        let research = ResearchRecordIndex::from_session(&session);
        for a in research.artifacts() {
            match a.kind() {
                // The paper header is the card itself, not one of its
                // artifacts — counting it would double-count the paper.
                // A connector is an edge, and a saved mindmap is a view of
                // the graph — neither is a note/table/figure of the paper.
                // The code-review kinds (#764) belong to code, not to the
                // paper, so they are not counted on its card either.
                ArtifactKind::Paper
                | ArtifactKind::Relation
                | ArtifactKind::Mindmap
                | ArtifactKind::Review
                | ArtifactKind::NeedsFix
                | ArtifactKind::Upstream
                | ArtifactKind::DeletedFunctions
                | ArtifactKind::Architecture => {}
                // The #743 prose kinds are text artifacts too, so they count
                // as notes on the card rather than adding a column.
                ArtifactKind::Note
                | ArtifactKind::Annotation
                | ArtifactKind::SourceReference
                | ArtifactKind::LessonSection
                | ArtifactKind::WalkStep
                | ArtifactKind::CodeWalk
                | ArtifactKind::RecipeStep => card.note_count += 1,
                ArtifactKind::Formula => card.formula_count += 1,
                ArtifactKind::DigitisedTable => card.table_count += 1,
                ArtifactKind::DigitisedGraph => card.graph_count += 1,
            }
        }
        card.summary = extract_summary(session.markdown());
    }

    let node = graph::paper_node(citekey);
    card.citation_count = graph
        .outlinks(&node)
        .iter()
        .filter(|e| e.kind == EdgeKind::Cites)
        .count();
    card.backlink_count = graph.backlinks(&node).len();
    card
}

/// `(title, "Family Year")`, both derived from the BibTeX entry — falls
/// back to the bare citekey when there is no bibliography entry yet (a
/// paper catalogued from metadata alone).
///
/// `pub(crate)` rather than private: reused by [`crate::app`]'s digitiser
/// panels to auto-fill a crop's document title from the active paper
/// (`op-u1m9`) instead of asking the user to retype what the library
/// already knows.
pub(crate) fn bib_display(root: &KovanRoot, citekey: &str) -> (String, String) {
    let fallback = (citekey.to_string(), String::new());
    let Ok(text) = std::fs::read_to_string(root.bibliography_path()) else {
        return fallback;
    };
    let Ok(entries) = kovan_literature::parse_bib_entries(&text) else {
        return fallback;
    };
    let Some(entry) = entries.into_iter().find(|e| e.cite_key == citekey) else {
        return fallback;
    };
    bib_display_from_fields(citekey, &entry.fields)
}

/// [`bib_display`]'s formatting of one entry's fields, shared with
/// [`BibCache`] so both produce the same labels.
fn bib_display_from_fields(
    citekey: &str,
    fields: &std::collections::BTreeMap<String, String>,
) -> (String, String) {
    let title = fields
        .get("title")
        .cloned()
        .unwrap_or_else(|| citekey.to_string());
    let author = fields.get("author").cloned().unwrap_or_default();
    let year = fields.get("year").cloned().unwrap_or_default();
    // BibTeX name order is "Family, Given and Family, Given ..."; the
    // display label wants only the first author's family name.
    let family = author
        .split(" and ")
        .next()
        .unwrap_or("")
        .split(',')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let author_year = [family, year]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (title, author_year)
}

/// One citation under a concept, as the hover list and right-click menu show
/// it (GitHub issue #245): `"Family Year"` and the title from the BibTeX
/// entry, falling back to the citekey, exactly as [`bib_display`] does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Citation {
    /// The citekey (library) or corpus id (corpus).
    pub citekey: String,
    /// The title, or the citekey when there is no BibTeX entry.
    pub title: String,
    /// `"Family Year"` of the first author, or empty.
    pub author_year: String,
    /// Where the entry lives: the user's library (openable today) or the
    /// built-in corpus (opened through the source resolver, #253).
    pub namespace: crate::node_id::Namespace,
}

impl Citation {
    /// `"Family Year — Title"`, or the title alone when there is no author
    /// or year.
    pub fn label(&self) -> String {
        if self.author_year.is_empty() {
            self.title.clone()
        } else {
            format!("{} — {}", self.author_year, self.title)
        }
    }
}

/// The library's BibTeX entries as `citekey -> (title, "Family Year")`,
/// re-read only when `references.bib` changes on disk.
///
/// [`bib_display`] re-reads and re-parses the whole file per paper, which is
/// fine for one label but not for a hover list redrawn every frame. This
/// caches the parse against the file's modification time and length; the formatting is
/// [`bib_display`]'s, so the two cannot disagree.
#[derive(Debug, Default)]
pub struct BibCache {
    /// Modification time and length of the file last parsed. Both, so an
    /// edit is seen even on a filesystem with coarse timestamps.
    stamp: Option<(std::time::SystemTime, u64)>,
    entries: std::collections::HashMap<String, (String, String)>,
}

impl BibCache {
    /// Refresh from `root`'s bibliography if it changed, then return the map.
    pub fn entries(
        &mut self,
        root: &KovanRoot,
    ) -> &std::collections::HashMap<String, (String, String)> {
        let path = root.bibliography_path();
        let stamp = std::fs::metadata(&path)
            .and_then(|m| Ok((m.modified()?, m.len())))
            .ok();
        if stamp.is_none() || stamp != self.stamp {
            self.stamp = stamp;
            self.entries.clear();
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Ok(parsed) = kovan_literature::parse_bib_entries(&text) {
                    for e in parsed {
                        let (title, author_year) = bib_display_from_fields(&e.cite_key, &e.fields);
                        self.entries
                            .insert(e.cite_key.clone(), (title, author_year));
                    }
                }
            }
        }
        &self.entries
    }
}

/// The papers classified directly under the concept at `path`, as
/// citations, sorted by author/year then citekey. `entries` comes from
/// [`BibCache::entries`].
pub fn concept_citations(
    index: &KnowledgeIndex,
    entries: &std::collections::HashMap<String, (String, String)>,
    path: &str,
) -> Vec<Citation> {
    let mut out: Vec<Citation> = index
        .papers_in(path)
        .into_iter()
        .map(|p| {
            let (title, mut author_year) = entries
                .get(&p.citekey)
                .cloned()
                .unwrap_or_else(|| (p.citekey.clone(), String::new()));
            // Say *why* a paper is here when it is not filed here itself
            // (#276). Without this a paper reached through one of its
            // artifacts is indistinguishable from one the user filed under
            // this concept, and the two are different statements.
            if p.via_artifacts.iter().any(|t| t == path) {
                let note = "via an artifact";
                author_year = if author_year.is_empty() {
                    note.to_string()
                } else {
                    format!("{author_year} \u{2014} {note}")
                };
            }
            Citation {
                citekey: p.citekey.clone(),
                title,
                author_year,
                namespace: crate::node_id::Namespace::Library,
            }
        })
        .collect();
    out.sort_by(|a, b| (&a.author_year, &a.citekey).cmp(&(&b.author_year, &b.citekey)));
    out
}

/// The prose under a `## Summary` heading, up to the next heading (or end
/// of document). Empty if there is no such heading.
fn extract_summary(markdown: &str) -> String {
    let Some(start) = markdown.find("## Summary") else {
        return String::new();
    };
    let after = &markdown[start + "## Summary".len()..];
    let end = after.find("\n#").unwrap_or(after.len());
    after[..end].trim().to_string()
}

/// Add a subtopic/subproject under `parent_path` (or a top-level topic when
/// `parent_path` is `""`) — matches the parent's own kind (a project's
/// child is a project, a topic's a topic), defaulting to a topic at the
/// shared root, where kind is not yet established.
///
/// Unconditional/GUI-free by design (see the module doc's "Android/Termux
/// portability" section) even though only [`MindmapState`]'s `gui`-gated
/// context menu calls it today — a future headless consumer (e.g. a
/// `kovan-cli` mindmap subcommand) can reuse it without pulling in `eframe`.
#[cfg_attr(
    not(all(feature = "gui", not(target_os = "android"))),
    allow(dead_code)
)]
pub(crate) fn create_subtopic(
    root: &KovanRoot,
    _index: &KnowledgeIndex,
    parent_path: &str,
    name: &str,
    kind: EntityKind,
) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("name must not be empty".to_string());
    }
    let slug = crate::classify::slugify(name);
    if slug.is_empty() {
        return Err("name has no usable characters for an id".to_string());
    }
    let parent_kind = kind;
    let tree_root = match parent_kind {
        EntityKind::Project => root.projects_dir(),
        _ => root.topics_dir(),
    };
    let dir = if parent_path.is_empty() {
        tree_root.join(&slug)
    } else {
        tree_root.join(parent_path).join(&slug)
    };
    // Every ancestor segment must exist as an entity or the new subtopic is
    // invisible: `index::scan_collections` skips a directory without a
    // `kovan.toml` and does **not** recurse into it, so a subtopic under a
    // **corpus** parent — whose path has no user directories behind it —
    // would be written to disk and then never indexed, never drawn
    // (maintainer, 2026-09-22). `ensure_classification_paths` is the same
    // routine ingestion and the sort dialog already use for exactly this.
    if !parent_path.is_empty() {
        let ancestors = vec![parent_path.to_string()];
        let (topics, projects) = match kind {
            EntityKind::Project => (Vec::new(), ancestors),
            _ => (ancestors, Vec::new()),
        };
        crate::entity::ensure_classification_paths(root, &topics, &projects)
            .map_err(|e| e.to_string())?;
    }
    let config = match parent_kind {
        EntityKind::Project => EntityConfig::project(slug, name),
        _ => EntityConfig::topic(slug, name),
    };
    config.save(&dir).map_err(|e| e.to_string())
}

/// The stand-in for "Add subtopic here…" when **no Kovan folder is open**:
/// a button that says why the action is unavailable and opens the setup
/// dialog. Returns `true` on the frame it is clicked.
///
/// Shown rather than hidden (maintainer, 2026-09-22, whose own words are the
/// label). Kovan draws its built-in nuclear-engineering map with no folder
/// at all (#247), so a first-time user right-clicks a corpus topic before
/// they have a library — and an entry that is simply absent is
/// indistinguishable from the feature not existing. It reads as a bug, and
/// the maintainer reported it as one ("i can't even see add subtopic").
/// Saying what is missing, and being the way to fix it, turns a dead end
/// into the next step.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn setup_prompt_item(ui: &mut egui::Ui) -> bool {
    let clicked = ui
        .button("please setup your kovan repo before adding subtopic")
        .on_hover_text("opens the Kovan setup dialog")
        .clicked();
    if clicked {
        ui.close();
    }
    clicked
}

/// The "Add subtopic" entry of a right-click menu: a button that arms
/// `draft` for a subtopic under `parent` (shown as `parent_label`) and
/// closes the menu. `parent` is a library concept path (`""` for the top of
/// the user's library). The half-typed name lives in `draft`, which the page
/// keeps between frames.
///
/// **The name is NOT typed here (fixed 2026-09-22).** This used to host the
/// text field and a Create button inside the context menu itself, and the
/// maintainer reported that "the box refuses to let me add topic": a
/// `TextEdit` inside an egui context menu does not reliably keep focus —
/// interacting with it can dismiss the menu that owns it, so the field
/// cannot be typed into. The entry now only *arms* the draft;
/// [`MindmapState::subtopic_dialog_ui`] draws a real window where the name
/// can actually be entered, which is also how every other text entry in this
/// app already works (the sort dialog, the connection dialogs).
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn subtopic_menu_item(
    ui: &mut egui::Ui,
    parent: &str,
    parent_label: &str,
    draft: &mut Option<(String, String, EntityKind)>,
) {
    for (label, kind, what) in [
        ("Add subtopic here\u{2026}", EntityKind::Topic, "subtopic"),
        ("Add project here\u{2026}", EntityKind::Project, "project"),
    ] {
        if ui
            .button(label)
            .on_hover_text(format!("a new {what} under {parent_label}"))
            .clicked()
        {
            *draft = Some((parent.to_string(), String::new(), kind));
            // Close the menu: the name is typed in the dialog
            // ([`MindmapState::subtopic_dialog_ui`]), not here.
            ui.close();
        }
    }
}

/// Equation `slug`'s title in `all`, or the slug when it is not there.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn equation_title(all: &[crate::equation::EquationEntry], slug: &str) -> String {
    all.iter().find(|e| e.slug == slug).map(|e| e.title.clone()).unwrap_or_else(|| slug.to_string())
}

/// The classification an equation added under concept `path` of `kind`
/// gets (maintainer, 2026-12-21: "add-equation" on the right-click menu):
/// that topic or project; none at the top of the library.
#[cfg(all(feature = "gui", not(target_os = "android")))]
pub(crate) fn equation_classification(kind: EntityKind, path: &str) -> crate::entity::Classification {
    let mut c = crate::entity::Classification::default();
    if path.is_empty() {
        return c;
    }
    match kind {
        EntityKind::Project => c.projects.push(path.to_string()),
        EntityKind::Topic | EntityKind::Paper | EntityKind::Equation => c.topics.push(path.to_string()),
    }
    c
}

/// The collection kind of a concept an equation can be added under: a
/// user topic or project, or a corpus topic (an equation filed under a
/// corpus topic is the user's own; the corpus stays read-only).
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn equation_kind(kind: crate::runtime_graph::ConceptKind) -> Option<EntityKind> {
    match kind {
        crate::runtime_graph::ConceptKind::Topic | crate::runtime_graph::ConceptKind::CorpusTopic => Some(EntityKind::Topic),
        crate::runtime_graph::ConceptKind::Project => Some(EntityKind::Project),
        crate::runtime_graph::ConceptKind::Unsorted | crate::runtime_graph::ConceptKind::Recent => None,
    }
}

/// "Add equation here…" on a right-click menu: asks for an editor on a new
/// equation under `label`.
///
/// GUI drawing code, exempt from the reaching-test rule; clicked by
/// `add_equation_here_opens_the_editor_and_saves_a_folder`.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn equation_menu_item(
    ui: &mut egui::Ui,
    kind: EntityKind,
    path: &str,
    label: &str,
    request: &mut Option<(crate::entity::Classification, String)>,
) {
    if ui
        .button("Add equation here\u{2026}")
        .on_hover_text(format!("a new equation under {label}: LaTeX in Kvim with a live preview, saved as its own .tex"))
        .clicked()
    {
        *request = Some((equation_classification(kind, path), label.to_string()));
        ui.close();
    }
}

/// An equation open in the mind map's editor: the shared editor, what it
/// is filed under, and the title it was last saved with.
#[cfg(all(feature = "gui", not(target_os = "android")))]
pub(crate) struct OpenEquation {
    pub editor: crate::app::equation_editor::EquationEditor,
    pub classification: crate::entity::Classification,
    /// The concept's name, shown in the hint.
    pub under: String,
    /// The title on disk, to tell whether a save must retitle it.
    pub saved_title: Option<String>,
}

/// A drag-and-drop move on the map (maintainer, 2026-12-17: "drag and
/// drop for mind map nodes"; dropped onto another card, "move it under
/// that card"): the concept dragged, and the concept it was dropped on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DropMove {
    /// The dragged concept's path, its kind and title.
    pub path: String,
    pub kind: EntityKind,
    pub title: String,
    /// The card it was dropped on: its path (the new parent) and title.
    pub new_parent: String,
    pub parent_title: String,
}

/// Whether the concept at `src` may be dropped on the concept at `dst`,
/// to move under it: the same kind (a topic under a topic, a project
/// under a project), not itself or one of its own sub-concepts, and not
/// where it already is. [`crate::concept_ops::plan`] refuses the first two
/// anyway; refusing them here means the card is never highlighted as a
/// place it cannot go.
pub(crate) fn drop_allowed(src: &str, src_kind: EntityKind, dst: &str, dst_kind: EntityKind) -> bool {
    let parent = src.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
    src_kind == dst_kind && src != dst && !dst.starts_with(&format!("{src}/")) && parent != dst
}

/// The entity kind a concept card offers as a drop target: the user's own
/// topics and projects; anything else (the corpus) is read-only.
pub(crate) fn parent_drop_kind(kind: crate::runtime_graph::ConceptKind) -> Option<EntityKind> {
    match kind {
        crate::runtime_graph::ConceptKind::Topic => Some(EntityKind::Topic),
        crate::runtime_graph::ConceptKind::Project => Some(EntityKind::Project),
        _ => None,
    }
}

/// The card a dragged concept would be dropped on, if the pointer is over
/// one it may move under ([`drop_allowed`]). `targets` is every user
/// concept card drawn this frame: its rectangle, path, kind and title.
#[cfg(all(feature = "gui", not(target_os = "android")))]
pub(crate) fn drop_target<'a>(
    targets: &'a [(egui::Rect, String, EntityKind, String)],
    pointer: egui::Pos2,
    src: &str,
    src_kind: EntityKind,
) -> Option<&'a (egui::Rect, String, EntityKind, String)> {
    targets
        .iter()
        .find(|(r, path, kind, _)| r.contains(pointer) && drop_allowed(src, src_kind, path, *kind))
}

/// The confirmation for a card dropped on another (2026-12-17): "Move
/// <title> under <parent>?", the plan's own summary (or why it cannot be
/// done), then Move and Cancel. `Some(true)` on Move, `Some(false)` on
/// Cancel, `None` while it waits. GUI drawing: reached by
/// `a_dropped_card_asks_before_it_moves`.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn drop_dialog_ui(ui: &mut egui::Ui, drop: &DropMove, preview: Result<String, String>) -> Option<bool> {
    let mut answer = None;
    egui::Window::new("Move concept here?")
        .id(egui::Id::new("mindmap-drop-move"))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ui.ctx(), |ui| {
            ui.set_max_width(420.0);
            ui.label(
                egui::RichText::new(format!("Move \u{201C}{}\u{201D} under \u{201C}{}\u{201D}?", drop.title, drop.parent_title))
                    .size(bugis::style::type_scale::PROMINENT),
            );
            let ok = preview.is_ok();
            match preview {
                Ok(summary) => {
                    ui.label(egui::RichText::new(summary).size(bugis::style::type_scale::SUPPORTING).weak());
                    ui.label(
                        egui::RichText::new("Everything under it moves too, and every reference follows.")
                            .size(bugis::style::type_scale::SUPPORTING)
                            .weak(),
                    );
                }
                Err(e) => {
                    ui.colored_label(ui.visuals().warn_fg_color, e);
                }
            }
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(ok, bugis::style::button("Move")).clicked() {
                    answer = Some(true);
                }
                if ui.add(bugis::style::button("Cancel")).clicked() {
                    answer = Some(false);
                }
            });
        });
    answer
}

/// The user-concept CRUD entries — Rename, Move and Delete — in the same
/// right-click menu as the add actions.
///
/// All three are **full** operations as of 2026-09-23: they rewrite every
/// reference to the paths involved, through
/// [`crate::concept_ops`]. ~~Rename changed the display name only, and
/// Delete was offered for an empty concept alone~~ — epic #241 had deferred
/// the transactional rewrite those need, and this now exists, so the limits
/// are gone. A populated concept can be renamed, moved or deleted, and the
/// papers and artifacts that named it follow.
///
/// Delete confirms first, showing the plan's own count of what it will
/// touch: it is the one irreversible action here, and "2 concepts, 4 files"
/// is what tells a user whether they meant it.
///
/// Corpus concepts get none of these: they are immutable and are not ours to
/// edit.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn concept_crud_items(
    ui: &mut egui::Ui,
    path: &str,
    title: &str,
    kind: EntityKind,
    rename: &mut Option<(String, EntityKind, String)>,
    move_to: &mut Option<(String, EntityKind, String)>,
    delete: &mut Option<(String, EntityKind)>,
) {
    if ui
        .button("Rename\u{2026}")
        .on_hover_text("renames it everywhere it is referenced")
        .clicked()
    {
        *rename = Some((path.to_string(), kind, title.to_string()));
        ui.close();
    }
    if ui
        .button("Move\u{2026}")
        .on_hover_text("re-parents it, with everything under it")
        .clicked()
    {
        *move_to = Some((path.to_string(), kind, String::new()));
        ui.close();
    }
    if ui
        .button("Delete\u{2026}")
        .on_hover_text("deletes it and everything under it")
        .clicked()
    {
        *delete = Some((path.to_string(), kind));
        ui.close();
    }
}

/// The "Add literature here…" entry: arms `draft` with the concept path
/// being filed under, and closes the menu. The paper is chosen in
/// [`MindmapState::literature_dialog_ui`] — a fuzzy search, for the same
/// focus reason the subtopic name is not typed in the menu either.
///
/// This is the inverse of the sort dialog: that one starts from a paper and
/// picks concepts, this one starts from a concept and picks a paper. Both
/// write the same thing — a path in the paper's classification — so a
/// library sorted either way is indistinguishable afterwards.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn literature_menu_item(
    ui: &mut egui::Ui,
    parent: &str,
    parent_label: &str,
    draft: &mut Option<(String, String)>,
) {
    if ui
        .button("Add literature here\u{2026}")
        .on_hover_text(format!("file a paper under {parent_label}"))
        .clicked()
    {
        *draft = Some((parent.to_string(), String::new()));
        ui.close();
    }
}

/// The "Add website/BibTeX here…" entry: asks for Ingest Website, filing under
/// this concept.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn website_menu_item(ui: &mut egui::Ui, concept: &str, label: &str, project: bool, request: &mut Option<(String, bool)>) {
    if ui
        .button("Add website/BibTeX here\u{2026}")
        .on_hover_text(format!("ingest a website and file it under {label}"))
        .clicked()
    {
        *request = Some((concept.to_string(), project));
        ui.close();
    }
}

/// "Add hyperlink…" on a concept's right-click menu (#285), beside "Add
/// subtopic…" where the maintainer asked for it.
///
/// Only arms the draft; the picking is done in
/// [`MindmapState::hyperlink_dialog_ui`], the same split the subtopic and
/// literature entries already use.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn hyperlink_menu_item(
    ui: &mut egui::Ui,
    source: &crate::node_id::NodeId,
    label: &str,
    draft: &mut Option<(crate::node_id::NodeId, String)>,
) {
    if ui
        .button("Add hyperlink\u{2026}")
        .on_hover_text(format!("link {label} to another concept on the map"))
        .clicked()
    {
        *draft = Some((source.clone(), String::new()));
        ui.close();
    }
}

/// One concept card: the concept from the runtime graph (corpus or library,
/// #249) and the papers it cites (GitHub issues #244, #245). Papers are not
/// cards; they are a concept's citations.
#[cfg(all(feature = "gui", not(target_os = "android")))]
#[derive(Debug, Clone)]
struct StarCard {
    concept: crate::runtime_graph::RuntimeConcept,
    citations: Vec<Citation>,
}

/// A light-blue hyperlink card in the star: another concept the one you are
/// on is linked to, from [`crate::connections`] (#285).
///
/// ~~A relation artifact whose other end is this concept draws as one of
/// these too.~~ **CORRECTED 2026-09-23** (maintainer: "differentiate between
/// artifacts and hyperlinks") — a relation is a [`LinkedArtifact`] and lives
/// on the card's right-click menu. Only the user's own concept-to-concept
/// hyperlinks are drawn as boxes.
#[cfg(all(feature = "gui", not(target_os = "android")))]
#[derive(Debug, Clone)]
struct LinkCard {
    /// What the card says.
    label: String,
    /// Where a double-click goes.
    target: LinkTarget,
    /// The other end, for the tooltip and for "Remove hyperlink".
    node: crate::node_id::NodeId,
    /// Whose link it is. A [`crate::corpus::ConnectionOrigin::KovanCorpus`]
    /// link (a concept-tree cross-link, 2026-10-06) is drawn the same way
    /// but cannot be removed.
    origin: crate::corpus::ConnectionOrigin,
}

/// The curated (built-in, read-only) links on `current`: the concept tree's
/// cross-links, from [`crate::corpus::curated_connections_for`], as link
/// cards. Needs no Kovan folder.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn curated_link_cards(
    index: Option<&KnowledgeIndex>,
    current: &crate::node_id::NodeId,
) -> Vec<LinkCard> {
    let here = crate::runtime_graph::canonical_concept(current);
    crate::corpus::curated_connections_for(&here)
        .into_iter()
        .map(|(c, other)| LinkCard {
            label: node_title(index, other),
            target: link_target(other),
            node: other.clone(),
            origin: c.origin,
        })
        .collect()
}

/// One artifact or paper joined to a concept by a [`crate::relation`] — an
/// annotation connected to this topic in the PDF reader, say.
///
/// **Not a card.** Maintainer, 2026-09-23: "artifacts should live in the
/// right click when i right click a box, hyperlinks can live as linked
/// boxes". So these are listed on the concept card's context menu, where
/// they cannot crowd the star, and only the user's own hyperlinks are drawn.
#[cfg(all(feature = "gui", not(target_os = "android")))]
#[derive(Debug, Clone)]
struct LinkedArtifact {
    /// `<citekey>#<artifact id>`, or the citekey alone for a whole paper.
    label: String,
    /// The relation's own kind, e.g. "supports".
    kind: String,
    /// The paper to open.
    citekey: String,
    /// The artifact inside it, when the linked end is an artifact rather
    /// than the whole paper: opening it goes there, not just to the paper.
    artifact: Option<String>,
    /// The standalone equation (its slug) when the linked end is one
    /// (2026-12-21); `citekey` is then empty.
    equation: Option<String>,
}

/// What double-clicking a [`LinkCard`] does.
#[cfg(all(feature = "gui", not(target_os = "android")))]
#[derive(Debug, Clone)]
enum LinkTarget {
    /// Travel to another concept.
    Concept(crate::node_id::NodeId),
    /// Open a paper.
    Paper(String),
    /// Open the paper, then go to this artifact in it (~~an artifact link
    /// opens the paper that owns it~~ CHANGED 2026-12-14: it goes to the
    /// artifact).
    Artifact {
        citekey: String,
        artifact: String,
    },
    /// Open a standalone equation in the editor (2026-12-21).
    Equation(String),
    /// A code item of the implementation map (gh:#2178), by Rust path;
    /// followed into Code Review where the source has it.
    Code(String),
}

/// The user's links, cached like [`BibCache`]: both files are re-read only
/// when their modification time or length changes, so drawing the map does
/// not parse `mindmap.md` sixty times a second.
#[cfg(all(feature = "gui", not(target_os = "android")))]
#[derive(Default)]
pub struct LinkCache {
    connections_stamp: Option<(std::time::SystemTime, u64)>,
    relations_stamp: Option<(std::time::SystemTime, u64)>,
    connections: Vec<crate::connections::Connection>,
    relations: Vec<crate::relation::UserRelation>,
}

#[cfg(all(feature = "gui", not(target_os = "android")))]
fn file_stamp(path: &std::path::Path) -> Option<(std::time::SystemTime, u64)> {
    std::fs::metadata(path)
        .and_then(|m| Ok((m.modified()?, m.len())))
        .ok()
}

#[cfg(all(feature = "gui", not(target_os = "android")))]
impl LinkCache {
    /// Re-read either file that changed since the last frame.
    fn refresh(&mut self, root: &KovanRoot) {
        let stamp = file_stamp(&root.mindmap_connections());
        if stamp.is_none() || stamp != self.connections_stamp {
            self.connections_stamp = stamp;
            self.connections = crate::connections::load(root);
        }
        let stamp = file_stamp(&root.mindmap_markdown());
        if stamp.is_none() || stamp != self.relations_stamp {
            self.relations_stamp = stamp;
            self.relations = crate::relation::connections_all(root);
        }
    }

    /// The concept hyperlinks on `current` — the light-blue cards drawn in
    /// its star (#285).
    ///
    /// **Only the user's own hyperlinks.** Relations from a paper are not
    /// cards: maintainer, 2026-09-23, "differentiate between artifacts and
    /// hyperlinks. artifacts should live in the right click when i right
    /// click a box, hyperlinks can live as linked boxes" — so they come out
    /// of [`Self::linked_artifacts`] and go on the card's menu instead.
    fn hyperlinks(
        &mut self,
        root: &KovanRoot,
        index: Option<&KnowledgeIndex>,
        current: &crate::node_id::NodeId,
    ) -> Vec<LinkCard> {
        self.refresh(root);
        crate::connections::for_node(&self.connections, current)
            .into_iter()
            .map(|other| LinkCard {
                label: node_title(index, other),
                target: link_target(other),
                node: other.clone(),
                origin: crate::corpus::ConnectionOrigin::User,
            })
            .collect()
    }

    /// The artifacts and papers connected to `node` by a relation — what a
    /// right-click on that concept's card offers (#286).
    ///
    /// `relation`'s endpoints are the older untyped `graph::NodeId` strings
    /// (`artifact:<citekey>#<id>`, `collection:<path>`), so they are read
    /// into typed ids before being compared — and **canonicalised** on both
    /// sides, for two different reasons. A connection made in the PDF reader
    /// names the *library* path of a topic: canonicalising the relation's end
    /// is what finds it for the **corpus** node the map shows for a mirrored
    /// path, and canonicalising `node` is what finds it when the user is on
    /// the mirror itself. The same trap `runtime_graph::canonical_concept`
    /// was written for after the Up button landed on the light-green mirror
    /// of a corpus topic.
    fn linked_artifacts(
        &mut self,
        root: &KovanRoot,
        index: Option<&KnowledgeIndex>,
        node: &crate::node_id::NodeId,
    ) -> Vec<LinkedArtifact> {
        self.linked_artifacts_with_equations(root, index, node, &[])
    }

    /// [`Self::linked_artifacts`], with standalone equations (2026-12-21)
    /// named by their titles in `equations` (by slug when absent).
    fn linked_artifacts_with_equations(
        &mut self,
        root: &KovanRoot,
        index: Option<&KnowledgeIndex>,
        node: &crate::node_id::NodeId,
        equations: &[crate::equation::EquationEntry],
    ) -> Vec<LinkedArtifact> {
        self.refresh(root);
        let here = crate::runtime_graph::canonical_concept(node);
        let mut out = Vec::new();
        for rel in &self.relations {
            let ends = [&rel.source, &rel.target].map(|e| {
                candidate_node_id(e).map(|id| (crate::runtime_graph::canonical_concept(&id), id))
            });
            let other = match &ends {
                [Some((canon, _)), Some((_, raw))] if *canon == here => raw,
                [Some((_, raw)), Some((canon, _))] if *canon == here => raw,
                _ => continue,
            };
            // Only literature and equation ends are artifacts; a concept on
            // the far side of a relation is someone else's hyperlink, not
            // this menu's business.
            match other.kind {
                crate::node_id::EntryKind::Literature => out.push(LinkedArtifact {
                    label: node_title(index, other),
                    kind: rel.kind.label().to_string(),
                    citekey: other.path.clone(),
                    artifact: other.artifact.clone(),
                    equation: None,
                }),
                crate::node_id::EntryKind::Equation => out.push(LinkedArtifact {
                    label: format!("\u{2211} {}", equation_title(equations, &other.path)),
                    kind: rel.kind.label().to_string(),
                    citekey: String::new(),
                    artifact: None,
                    equation: Some(other.path.clone()),
                }),
                crate::node_id::EntryKind::Concept => {}
                // Code items are not artifacts (gh:#2178).
                crate::node_id::EntryKind::Code => {}
            }
        }
        out
    }
}

/// How a node is named on a card or a menu entry: an artifact by the paper
/// it is in plus its own id (the identity the reader shows, never a guessed
/// heading), a concept by its title.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn node_title(index: Option<&KnowledgeIndex>, node: &crate::node_id::NodeId) -> String {
    match &node.artifact {
        Some(artifact) => format!("{}#{artifact}", node.path),
        None => crate::runtime_graph::concept(index, node)
            .map(|c| c.title)
            .unwrap_or_else(|| node.path.clone()),
    }
}

/// Where a link to `node` goes: another concept travels, a paper opens, and
/// an artifact opens its paper and then goes to the artifact (~~a
/// literature node (a paper, or one of its artifacts) opens that paper~~
/// CHANGED 2026-12-14: the artifact id was dropped here).
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn link_target(node: &crate::node_id::NodeId) -> LinkTarget {
    match node.kind {
        crate::node_id::EntryKind::Concept => LinkTarget::Concept(node.clone()),
        crate::node_id::EntryKind::Literature => match &node.artifact {
            Some(artifact) => LinkTarget::Artifact {
                citekey: node.path.clone(),
                artifact: artifact.clone(),
            },
            None => LinkTarget::Paper(node.path.clone()),
        },
        crate::node_id::EntryKind::Equation => LinkTarget::Equation(node.path.clone()),
        crate::node_id::EntryKind::Code => LinkTarget::Code(match node.rust_path() {
            Some(p) => p,
            None => node.path.clone(),
        }),
    }
}

/// The action following `target` asks of the caller, or `None` for a
/// concept (the map travels there itself). One place for the double-click
/// and the "Follow" menu item, so the two cannot drift.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn follow_action(target: &LinkTarget) -> Option<MindmapAction> {
    match target {
        LinkTarget::Concept(_) => None,
        LinkTarget::Paper(citekey) => Some(MindmapAction::OpenPaper(citekey.clone())),
        LinkTarget::Artifact { citekey, artifact } => Some(MindmapAction::OpenArtifact {
            citekey: citekey.clone(),
            artifact: artifact.clone(),
        }),
        LinkTarget::Equation(slug) => Some(MindmapAction::OpenEquation(slug.clone())),
        // Needs the collected source to say where it is (gh:#2178): the card
        // asks for Code Review itself.
        LinkTarget::Code(_) => None,
    }
}

/// The action opening a linked artifact from a concept's menu asks for:
/// the artifact when the link names one, the paper otherwise.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn linked_artifact_action(linked: &LinkedArtifact) -> MindmapAction {
    if let Some(slug) = &linked.equation {
        return MindmapAction::OpenEquation(slug.clone());
    }
    match &linked.artifact {
        Some(artifact) => MindmapAction::OpenArtifact {
            citekey: linked.citekey.clone(),
            artifact: artifact.clone(),
        },
        None => MindmapAction::OpenPaper(linked.citekey.clone()),
    }
}

/// Where a card sits in the star, for drawing and for which controls it has.
#[cfg(all(feature = "gui", not(target_os = "android")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CardRole {
    /// The concept you are on, at the centre. Not draggable.
    Centre,
    /// Ring card `i`, a direct sub-concept; can be expanded in place.
    Ring(usize),
    /// Sub-concept `k` of ring card `i`, shown because `i` is expanded.
    Fan(usize, usize),
}

/// An action a view offers on a citation, beyond "Open".
///
/// Views differ in what they can do with a paper, so each passes the set it
/// supports to [`citations_menu`] rather than the menu hard-coding one
/// "secondary" slot. The Mindmap offers both; the Wiki offers Reclassify.
#[cfg(all(feature = "gui", not(target_os = "android")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CitationAction {
    /// Show the paper's literature card (§9).
    LiteratureCard,
    /// Sort the paper into topics/projects (`op-j3ib`).
    Reclassify,
}

#[cfg(all(feature = "gui", not(target_os = "android")))]
impl CitationAction {
    /// The menu label for this action.
    pub(crate) fn label(self) -> &'static str {
        match self {
            CitationAction::LiteratureCard => "Literature card",
            CitationAction::Reclassify => "Sort into…",
        }
    }
}

/// What a click in a citation list asked for.
#[cfg(all(feature = "gui", not(target_os = "android")))]
pub(crate) enum CitationPick {
    /// Open the paper (a back/forward step).
    Open(String),
    /// Open the standard-corpus document with this corpus id.
    OpenCorpus(String),
    /// One of the view's extra actions, on this citekey.
    Action(CitationAction, String),
}

/// The read-only citation list shown when hovering a concept: at most
/// [`HOVER_CITATION_LIMIT`] entries, then a count of the rest (the
/// right-click menu lists them all).
#[cfg(all(feature = "gui", not(target_os = "android")))]
pub(crate) fn citations_hover(ui: &mut egui::Ui, title: &str, citations: &[Citation]) {
    ui.strong(title);
    if citations.is_empty() {
        ui.weak("no citations");
        return;
    }
    ui.weak(format!(
        "{} citation(s) — right-click to open",
        citations.len()
    ));
    for c in citations.iter().take(HOVER_CITATION_LIMIT) {
        ui.label(format!("\u{1F4C4} {}", c.label()));
    }
    if citations.len() > HOVER_CITATION_LIMIT {
        ui.weak(format!(
            "… and {} more",
            citations.len() - HOVER_CITATION_LIMIT
        ));
    }
}

/// Most citations the hover list shows before summarising the rest. A UX
/// choice: a tooltip taller than this stops being glanceable.
#[cfg(all(feature = "gui", not(target_os = "android")))]
const HOVER_CITATION_LIMIT: usize = 12;

/// The actionable citation list in a concept's right-click menu: every
/// library citation as a sub-menu with "Open" and each of `actions`, and
/// every standard-corpus citation as one button that opens it (2026-10-06).
/// ~~Corpus
/// citations are listed but not yet actionable: they open through the source
/// resolver (#253).~~ **CORRECTED 2026-09-30**: a corpus citation's "Open"
/// is enabled ([`CitationPick::OpenCorpus`]); its other actions stay
/// disabled, since they act on a library paper.
#[cfg(all(feature = "gui", not(target_os = "android")))]
pub(crate) fn citations_menu(
    ui: &mut egui::Ui,
    citations: &[Citation],
    actions: &[CitationAction],
) -> Option<CitationPick> {
    let mut pick = None;
    if citations.is_empty() {
        ui.weak("no citations");
        return None;
    }
    ui.weak(format!("Citations ({})", citations.len()));
    egui::ScrollArea::vertical()
        .id_salt("citations-menu")
        .max_height(320.0)
        .show(ui, |ui| {
            for c in citations {
                let actionable = c.namespace == crate::node_id::Namespace::Library;
                // A standard-corpus document has nothing to do but open, so
                // one click opens it (2026-10-06: "pdfs should be able to
                // open from the mindmap"); a library paper keeps its menu.
                if !actionable {
                    if ui
                        .button(format!("\u{1F4C4} {}", c.label()))
                        .on_hover_text("Open in the PDF reader")
                        .clicked()
                    {
                        pick = Some(CitationPick::OpenCorpus(c.citekey.clone()));
                        ui.close();
                    }
                    continue;
                }
                ui.menu_button(format!("\u{1F4C4} {}", c.label()), |ui| {
                    let not_yet = "Open the corpus document first; its notes paper is \
                                   filed then";
                    if ui.button("Open").clicked() {
                        pick = Some(if actionable {
                            CitationPick::Open(c.citekey.clone())
                        } else {
                            CitationPick::OpenCorpus(c.citekey.clone())
                        });
                        ui.close();
                    }
                    for action in actions {
                        if ui
                            .add_enabled(actionable, egui::Button::new(action.label()))
                            .on_disabled_hover_text(not_yet)
                            .clicked()
                        {
                            pick = Some(CitationPick::Action(*action, c.citekey.clone()));
                            ui.close();
                        }
                    }
                });
            }
        });
    pick
}

/// Smallest and largest zoom the page allows. Drawing limits: below the
/// minimum the card text is unreadable, above the maximum one card fills the
/// screen.
#[cfg(all(feature = "gui", not(target_os = "android")))]
const ZOOM_LIMITS: (f64, f64) = (0.15, 4.0);

/// Factor one press of the zoom buttons changes the zoom by.
#[cfg(all(feature = "gui", not(target_os = "android")))]
const ZOOM_STEP: f64 = 1.25;

/// Card title size at zoom 1, points; it scales with the zoom. ~~14 pt~~
/// **CHANGED 2026-12-17** (maintainer: raise the cards to the shared type
/// scale): the bugis card-title role, 17.5 pt.
#[cfg(all(feature = "gui", not(target_os = "android")))]
const CARD_FONT_SIZE: f64 = bugis::style::type_scale::PROMINENT as f64;

/// A card's second line (counts, "hyperlink", "up one level") at zoom 1:
/// the bugis metadata role, 13 pt (was 0.78 of the 14 pt title, 10.9 pt).
#[cfg(all(feature = "gui", not(target_os = "android")))]
const CARD_DETAIL_FONT_SIZE: f64 = bugis::style::type_scale::METADATA as f64;

/// The centre card's title at zoom 1 (maintainer direction, 2026-10-06: the
/// central node bigger in font size). ~~1.35 × the card title (18.9 pt)~~
/// **CHANGED 2026-12-17:** the bugis section-heading role, 20 pt, so two
/// wrapped lines and the counts still fit the 72 pt centre card.
#[cfg(all(feature = "gui", not(target_os = "android")))]
const CENTRE_FONT_SIZE: f64 = bugis::style::type_scale::SECTION_HEADING as f64;

/// A link card's fill: "light blue boxes with dark blue underlined text,
/// just like hyperlinks in markdown or wikipedia" (maintainer, 2026-09-23,
/// #285). Solid rather than the 25 % wash the concept cards use, because
/// what makes a hyperlink recognisable is the block of pale colour behind
/// dark text, not a tint of the border.
#[cfg(all(feature = "gui", not(target_os = "android")))]
const LINK_FILL: egui::Color32 = egui::Color32::from_rgb(198, 224, 250);

/// A link card's text, border and underline — the dark blue every wiki
/// trains the eye to read as "this goes somewhere". Dark enough to carry
/// the contrast against [`LINK_FILL`] in either theme, since the fill is a
/// fixed light colour rather than a themed one.
#[cfg(all(feature = "gui", not(target_os = "android")))]
const LINK_TEXT: egui::Color32 = egui::Color32::from_rgb(20, 60, 160);

/// An equation card's fill (2026-12-21): a pale violet block, fixed like
/// [`LINK_FILL`], so an equation reads as neither a concept nor a link.
#[cfg(all(feature = "gui", not(target_os = "android")))]
const EQUATION_FILL: egui::Color32 = egui::Color32::from_rgb(232, 222, 248);

/// An equation card's text, border and connector: a dark violet with the
/// contrast against [`EQUATION_FILL`] in either theme.
#[cfg(all(feature = "gui", not(target_os = "android")))]
const EQUATION_TEXT: egui::Color32 = egui::Color32::from_rgb(80, 40, 140);

/// The equations drawn as cards in the star centred on `current` (of
/// concept kind `centre_kind`): those filed under it, or the unfiled ones
/// at the top of the library (2026-12-21, maintainer: equations as nodes).
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn equation_cards_for(
    all: &[crate::equation::EquationEntry],
    current: Option<&crate::node_id::NodeId>,
    centre_kind: Option<EntityKind>,
) -> Vec<crate::equation::EquationEntry> {
    match (current, centre_kind) {
        (None, _) => all.iter().filter(|e| e.classification.is_empty()).cloned().collect(),
        (Some(id), Some(kind)) => crate::equation::under(all, kind, &id.path),
        (Some(_), None) => Vec::new(),
    }
}

/// The page's pan/zoom state, kept between frames (GitHub issue #243).
#[cfg(all(feature = "gui", not(target_os = "android")))]
#[derive(Debug, Clone, Copy, PartialEq)]
struct MapViewport {
    /// Zoom chosen by the user; `None` fits the whole star to the viewport
    /// (the starting view, and what Fit returns to).
    zoom: Option<f64>,
    /// Re-centre on the next frame: set on opening, on Fit and Re-centre, on
    /// moving to another concept, and when a fitted view is resized.
    recentre: bool,
    /// The last frame drawn, so a zoom keeps the middle of the view where it
    /// was, and a change in the map's extent (a drag, an expand) does not
    /// shift what is on screen.
    last_zoom: f64,
    last_offset: (f64, f64),
    last_viewport: (f64, f64),
    last_origin: Option<(f64, f64)>,
}

#[cfg(all(feature = "gui", not(target_os = "android")))]
impl Default for MapViewport {
    fn default() -> Self {
        Self {
            zoom: None,
            recentre: true,
            last_zoom: 0.0,
            last_offset: (0.0, 0.0),
            last_viewport: (0.0, 0.0),
            last_origin: None,
        }
    }
}

#[cfg(all(feature = "gui", not(target_os = "android")))]
pub struct MindmapState {
    /// The concept at the centre; `None` is the top, where the corpus root
    /// and the user's own top-level concepts sit side by side.
    current: Option<crate::node_id::NodeId>,
    /// The selected card's node id, or `"paper:<citekey>"` while a
    /// literature card is shown.
    selected: Option<String>,
    message: String,
    viewport: MapViewport,
    /// The concept the view was last centred on; moving to another one
    /// re-centres.
    centred_on: Option<Option<crate::node_id::NodeId>>,
    /// Concepts expanded in place (#246). A concept is only ever a ring card
    /// in its parent's star, so one set serves every star.
    expanded: std::collections::HashSet<crate::node_id::NodeId>,
    /// Cards dragged to a position of the user's choosing (#246), keyed by
    /// `(centre concept, card)` as strings, in world units relative to that
    /// star's centre: a concept pinned in one star is not pinned in another.
    pinned: std::collections::HashMap<(String, String), crate::mindmap_layout::Point>,
    /// The subtopic name being typed in a right-click menu, and the library
    /// concept path it will go under.
    subtopic_draft: Option<(String, String, EntityKind)>,
    /// A pending "Add literature here…": the concept path being filed
    /// under, and what is typed in its fuzzy search.
    literature_draft: Option<(String, String)>,
    /// A pending "Rename…": the concept path, its kind, and the new name
    /// being typed.
    rename_draft: Option<(String, EntityKind, String)>,
    /// A pending "Move…": the concept path, its kind, and the destination
    /// parent being searched for.
    move_draft: Option<(String, EntityKind, String)>,
    /// A pending "Delete…", awaiting confirmation.
    delete_draft: Option<(String, EntityKind)>,
    /// A card dropped on another (2026-12-17), awaiting confirmation: a
    /// drop is easier to make by accident than a choice in "Move…".
    drop_draft: Option<DropMove>,
    /// A pending "Add hyperlink…" (#285): the concept the link starts from,
    /// and what is typed in its fuzzy search.
    hyperlink_draft: Option<(crate::node_id::NodeId, String)>,
    /// The user's links into the current star (#285, #286), re-read only
    /// when their files change.
    links: LinkCache,
    bib: BibCache,
    /// The code reviews of the folder's mounted code repositories, by
    /// concept (GitHub #844): the last result of [`Self::code_reviews_job`].
    code_reviews: Vec<crate::code_review_artifacts::CodeReviewArtifact>,
    /// Collecting them runs the staleness engine over each repository, so
    /// it runs on a worker and the map draws from the last result.
    code_reviews_job: Option<crate::stamping::flow::Worker<Vec<crate::code_review_artifacts::CodeReviewArtifact>>>,
    /// The Kovan folder `code_reviews` was collected for; `None` asks for a
    /// fresh collection.
    code_reviews_for: Option<std::path::PathBuf>,
    /// The code items of those repositories (gh:#2178); `None` until read.
    code: Option<crate::mindmap_code::CodeIndex>,
    code_job: Option<crate::stamping::flow::Worker<crate::mindmap_code::CodeIndex>>,
    /// The equation open in the editor (2026-12-21); while it is, the
    /// editor is drawn in place of the map.
    equation: Option<OpenEquation>,
    /// The library's equations, re-read when `equations/` changes.
    equations: Vec<crate::equation::EquationEntry>,
    equations_stamp: Option<(std::time::SystemTime, u64)>,
    /// A pending "Delete equation", awaiting confirmation: its slug, title
    /// and how many connections go with it.
    equation_delete: Option<(String, String, usize)>,
}

#[cfg(all(feature = "gui", not(target_os = "android")))]
impl Default for MindmapState {
    /// Opens on the corpus root, so a fresh Kovan shows the standard map
    /// (~~Nuclear Engineering~~ the 19 IAEA issues since 2026-10-06)
    /// and its branches (maintainer brief, 2026-09-22).
    fn default() -> Self {
        Self {
            current: Some(crate::node_id::NodeId::concept(
                crate::node_id::Namespace::Corpus,
                crate::corpus::ROOT_TOPIC,
            )),
            selected: None,
            message: String::new(),
            viewport: MapViewport::default(),
            centred_on: None,
            expanded: Default::default(),
            pinned: Default::default(),
            subtopic_draft: None,
            literature_draft: None,
            rename_draft: None,
            move_draft: None,
            drop_draft: None,
            delete_draft: None,
            hyperlink_draft: None,
            links: LinkCache::default(),
            bib: BibCache::default(),
            code_reviews: Vec::new(),
            code_reviews_job: None,
            code_reviews_for: None,
            code: None,
            code_job: None,
            equation: None,
            equations: Vec::new(),
            equations_stamp: None,
            equation_delete: None,
        }
    }
}

/// The [`crate::node_id::NodeId`] behind a finder candidate's node string
/// (#285).
///
/// `library_candidates` mixes two identity syntaxes: a library collection
/// arrives as `collection:<path>` (the older untyped [`crate::graph`] form)
/// and a corpus topic as its `NodeId`'s own string. Both are read here so
/// nothing downstream has to know which it got.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn candidate_node_id(node: &str) -> Option<crate::node_id::NodeId> {
    crate::node_id::NodeId::parse(node)
        .ok()
        .or_else(|| crate::node_id::NodeId::from_graph_id(node))
}

/// A string key for "the star centred on `current`", for pins.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn star_key(current: &Option<crate::node_id::NodeId>) -> String {
    current
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default()
}

/// Where the star's cards go when nothing is pinned, for the star centred on
/// `current`, whose ring card `i` shows `fan_sizes[i]` sub-concepts.
///
/// On the standard corpus's root the 19 IAEA infrastructure issues are laid
/// out in rows beneath the centre, six, seven and six, read left to right in
/// their numbered order: the positions of the IAEA's Milestones icon chart
/// (maintainer direction, 2026-10-14; positions only, none of its visuals).
/// Any card past the nineteenth (a user subtopic or link at the root) goes
/// on in rows of seven ([`crate::mindmap_view::milestones_rows`]). Every
/// other star is the ring, turned half a step when the parent card is shown
/// (#283).
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn auto_layout(
    current: Option<&crate::node_id::NodeId>,
    fan_sizes: &[usize],
    has_parent: bool,
) -> crate::mindmap_view::StarLayout {
    use crate::mindmap_view::{milestones_rows, rows_layout, star_layout_with_parent};
    let at_corpus_root = current.is_some_and(|c| {
        c.namespace == crate::node_id::Namespace::Corpus
            && c.kind == crate::node_id::EntryKind::Concept
            && c.path == crate::corpus::ROOT_TOPIC
    });
    if at_corpus_root {
        rows_layout(fan_sizes, &milestones_rows(fan_sizes.len()))
    } else {
        star_layout_with_parent(fan_sizes, has_parent)
    }
}

#[cfg(all(feature = "gui", not(target_os = "android")))]
impl MindmapState {
    /// Ask for the code reviews to be collected again the next time the map
    /// is drawn (the caller knows reviews may have changed: Code Review was
    /// shown, or a repository was added).
    pub fn invalidate_code_reviews(&mut self) {
        self.code_reviews_for = None;
    }

    /// The code reviews last collected.
    pub fn code_reviews(&self) -> &[crate::code_review_artifacts::CodeReviewArtifact] {
        &self.code_reviews
    }

    /// Set the code reviews directly (tests; the app uses the worker).
    pub fn set_code_reviews(&mut self, all: Vec<crate::code_review_artifacts::CodeReviewArtifact>) {
        self.code_reviews = all;
    }

    /// Take a finished collection, and start one when the folder changed
    /// or a fresh one was asked for. Never waits. Returns whether a
    /// collection is running (the caller repaints to pick it up).
    pub fn poll_code_reviews(&mut self, root: Option<&KovanRoot>) -> bool {
        if let Some(found) = self.code_reviews_job.as_ref().and_then(|j| j.try_take()) {
            self.code_reviews = found;
            self.code_reviews_job = None;
        }
        if let Some(found) = self.code_job.as_ref().and_then(|j| j.try_take()) {
            self.code = Some(found);
            self.code_job = None;
        }
        let Some(root) = root else {
            self.code_reviews.clear();
            self.code = None;
            self.code_reviews_for = None;
            return false;
        };
        if self.code_reviews_job.is_none() && self.code_reviews_for.as_deref() != Some(root.path()) {
            self.code_reviews_for = Some(root.path().to_path_buf());
            let repos = root.code_repos();
            if repos.is_empty() {
                self.code_reviews.clear();
                self.code = None;
            } else {
                let code_repos = repos.clone();
                self.code_job = Some(crate::stamping::flow::Worker::spawn(move || crate::mindmap_code::collect(&code_repos)));
                self.code_reviews_job =
                    Some(crate::stamping::flow::Worker::spawn(move || crate::code_review_artifacts::collect(&repos)));
            }
        }
        self.code_reviews_job.is_some() || self.code_job.is_some()
    }

    /// The concept at the centre (`None` is the top). Read by the app's
    /// back/forward history (#242).
    pub(crate) fn current(&self) -> Option<&crate::node_id::NodeId> {
        self.current.as_ref()
    }

    /// Centre the map on `concept`: how back/forward, and the Wiki sharing
    /// its location with this view, move the map (#242). A selection or
    /// half-typed subtopic belongs to the old centre, so both are cleared.
    pub(crate) fn set_current(&mut self, concept: Option<crate::node_id::NodeId>) {
        if self.current != concept {
            self.current = concept;
            self.selected = None;
            self.subtopic_draft = None;
            self.literature_draft = None;
            self.rename_draft = None;
            self.move_draft = None;
            self.delete_draft = None;
            self.drop_draft = None;
            self.hyperlink_draft = None;
        }
    }

    fn card(
        index: Option<&KnowledgeIndex>,
        entries: &std::collections::HashMap<String, (String, String)>,
        concept: crate::runtime_graph::RuntimeConcept,
    ) -> StarCard {
        let citations = crate::runtime_graph::citations(index, entries, &concept.id);
        StarCard { concept, citations }
    }

    /// The star for `current`: the centre card (the concept itself, or
    /// `None` at the top, which is not a modelled entity) and the ring of its
    /// direct sub-concepts, from the runtime graph (corpus and library).
    fn star_cards(
        index: Option<&KnowledgeIndex>,
        entries: &std::collections::HashMap<String, (String, String)>,
        current: Option<&crate::node_id::NodeId>,
    ) -> (Option<StarCard>, Vec<StarCard>) {
        let centre = current
            .and_then(|id| crate::runtime_graph::concept(index, id))
            .map(|c| Self::card(index, entries, c));
        let ring = crate::runtime_graph::children(index, current)
            .into_iter()
            .map(|c| Self::card(index, entries, c))
            .collect();
        (centre, ring)
    }

    /// Card colour by kind.
    ///
    /// **The two greens carry meaning** (maintainer, 2026-09-22, #274):
    /// **dark green is the built-in corpus and is immutable; light green is
    /// the user's own topics and is editable.** Since a corpus topic now
    /// accepts a user subtopic, the two sit side by side in the same map and
    /// the colour is how you tell which is which at a glance.
    ///
    /// Colour is never the *only* signal: the card's right-click menu still
    /// prints "built-in corpus (read-only)", for anyone who cannot separate
    /// the greens. Both are mid-luminance so they read against the light and
    /// the dark theme alike.
    ///
    /// **Projects are light lilac** (maintainer, 2026-09-22) — off the
    /// green axis entirely, because a project is a different *kind* of thing
    /// from a topic rather than a different owner of one. Unsorted and
    /// Recently-opened stay grey-ish: they are inboxes, not concepts.
    fn color_for(kind: crate::runtime_graph::ConceptKind) -> egui::Color32 {
        use crate::runtime_graph::ConceptKind;
        match kind {
            ConceptKind::CorpusTopic => egui::Color32::from_rgb(56, 124, 68),
            ConceptKind::Topic => egui::Color32::from_rgb(150, 210, 140),
            ConceptKind::Project => egui::Color32::from_rgb(198, 176, 232),
            ConceptKind::Unsorted => egui::Color32::from_gray(150),
            // A slightly warmer grey than Unsorted: both are inboxes
            // rather than concepts, and they sit side by side, so they
            // must read as the same family but not as each other.
            ConceptKind::Recent => egui::Color32::from_rgb(170, 160, 140),
        }
    }

    /// Draw the mindmap and process this frame's interaction. Returns
    /// `Some` when the caller should navigate to a paper's Research
    /// workspace. Every library argument is optional: with no Kovan folder
    /// open the map shows the built-in corpus alone.
    /// The library's equations, re-read only when `equations/` changes
    /// (a folder added or removed) or after a save here.
    fn equations(&mut self, root: &KovanRoot) -> Vec<crate::equation::EquationEntry> {
        let stamp = file_stamp(&crate::equation::equations_dir(root));
        if stamp.is_none() || stamp != self.equations_stamp {
            self.equations_stamp = stamp;
            self.equations = crate::equation::list(root);
        }
        self.equations.clone()
    }

    /// Open equation `slug` in the editor.
    pub(crate) fn open_equation(&mut self, root: &KovanRoot, slug: &str) {
        let Some(entry) = self.equations(root).into_iter().find(|e| e.slug == slug) else {
            self.message = format!("no equation {slug}");
            return;
        };
        let body = match crate::equation::read_body(root, slug) {
            Ok(b) => b,
            Err(e) => {
                self.message = e.to_string();
                return;
            }
        };
        let under = entry.classification.topics.iter().chain(&entry.classification.projects).next().cloned().unwrap_or_else(|| "the top of your library".to_string());
        self.equation = Some(OpenEquation {
            editor: crate::app::equation_editor::EquationEditor::new(Some(slug.to_string()), entry.title.clone(), &body),
            classification: entry.classification,
            under,
            saved_title: Some(entry.title),
        });
    }

    /// The slug of the equation open in the editor, if one is saved.
    #[cfg(test)]
    pub(crate) fn open_equation_slug(&self) -> Option<&str> {
        self.equation.as_ref().and_then(|o| o.editor.id.as_deref())
    }

    /// Ask to delete equation `slug` (titled `title`): the confirmation
    /// says what goes with it.
    pub(crate) fn ask_delete_equation(&mut self, root: &KovanRoot, slug: &str, title: &str) {
        self.equation_delete = Some((slug.to_string(), title.to_string(), crate::equation::connection_count(root, slug)));
    }

    /// Delete the equation the confirmation was for (2026-12-21): its
    /// folder and connections, in one write; the editor closes if it was
    /// open on it.
    fn delete_equation(&mut self, root: &KovanRoot) {
        let Some((slug, title, _)) = self.equation_delete.take() else { return };
        match crate::equation::delete(root, &slug) {
            Ok(gone) => {
                if self.equation.as_ref().and_then(|o| o.editor.id.as_deref()) == Some(slug.as_str()) {
                    self.equation = None;
                }
                self.equations_stamp = None;
                // Its connections went too: re-read them.
                self.links = LinkCache::default();
                self.message = format!("deleted equation {title} ({} file(s), {} connection(s))", gone.files, gone.connections);
            }
            Err(e) => self.message = format!("could not delete {title}: {e}"),
        }
    }

    /// The delete confirmation (an explicit confirmation for a destructive
    /// operation, kovan UI rule 5): what goes, that it cannot be undone,
    /// Delete and Cancel.
    ///
    /// GUI drawing code, exempt from the reaching-test rule; clicked by
    /// `add_equation_here_opens_the_editor_and_saves_a_folder`.
    fn equation_delete_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot) {
        let Some((slug, title, connections)) = self.equation_delete.clone() else { return };
        let mut delete = false;
        let mut cancel = false;
        egui::Window::new("Delete equation?")
            // Over the map's own canvas layer.
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ui.ctx(), |ui| {
                ui.add(egui::Label::new(bugis::style::supporting(format!(
                    "Delete \u{201C}{title}\u{201D}? This removes its whole folder, equations/{slug}/ (kovan.toml, kovan.md, {slug}.tex and anything else in it), and {connections} connection(s) to it. It cannot be undone."
                ))).wrap());
                ui.horizontal(|ui| {
                    if ui.add(bugis::style::button("Delete")).clicked() {
                        delete = true;
                    }
                    if ui.add(bugis::style::button("Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if delete {
            self.delete_equation(root);
        } else if cancel {
            self.equation_delete = None;
        }
    }

    /// Open an editor on a new equation filed under `classification`.
    pub(crate) fn new_equation(&mut self, classification: crate::entity::Classification, under: String) {
        self.equation = Some(OpenEquation {
            editor: crate::app::equation_editor::EquationEditor::new(None, "Equation".to_string(), ""),
            classification,
            under,
            saved_title: None,
        });
    }

    /// Save the open equation: a new one becomes `equations/<slug>/`, an
    /// existing one has its `.tex` replaced, and a changed name retitles it.
    /// False, with the reason in the editor, when a write failed.
    fn save_equation(&mut self, root: &KovanRoot, open: &mut OpenEquation) -> bool {
        let now = kovan_common::review::signed_at::now_utc();
        let body = open.editor.text();
        let name = open.editor.name_to_save();
        let result = match open.editor.id.clone() {
            None => match crate::equation::create(root, &name, open.classification.clone(), &body, &now) {
                Ok(slug) => {
                    open.editor.id = Some(slug);
                    open.saved_title = Some(name.clone());
                    Ok(())
                }
                Err(e) => Err(e),
            },
            Some(slug) => match crate::equation::save(root, &slug, &body, &now) {
                Ok(()) if open.saved_title.as_deref() != Some(name.as_str()) => {
                    match crate::equation::retitle(root, &slug, &name, &now) {
                        Ok(()) => {
                            open.saved_title = Some(name.clone());
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                }
                other => other,
            },
        };
        // Our own write: re-read the list next frame.
        self.equations_stamp = None;
        match result {
            Ok(()) => {
                open.editor.saved();
                true
            }
            Err(e) => {
                open.editor.failed(&e.to_string());
                false
            }
        }
    }

    /// The equation editor, drawn in place of the map while an equation is
    /// open: true while it stays open.
    ///
    /// GUI drawing code, exempt from the reaching-test rule; drawn by
    /// `add_equation_here_opens_the_editor_and_saves_a_folder`.
    fn equation_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot) -> bool {
        let Some(mut open) = self.equation.take() else { return false };
        let hint = format!(
            "An equation under {}, in its own folder (equations/<name>/: kovan.toml, kovan.md and the .tex). LaTeX as it goes inside \\begin{{document}}: prose, $…$ inline, $$…$$ or \\[…\\] displayed; the .tex compiles with pdflatex on its own.",
            open.under
        );
        let intent = open.editor.ui_with_delete(ui, &hint, "Save the equation and return to the map", true);
        if intent.delete {
            if let Some(slug) = open.editor.id.clone() {
                self.ask_delete_equation(root, &slug, &open.editor.name_to_save());
            }
        }
        let mut back = intent.back;
        if intent.save && !self.save_equation(root, &mut open) {
            back = false;
        }
        if !back {
            self.equation = Some(open);
        }
        !back
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        root: Option<&KovanRoot>,
        index: Option<&KnowledgeIndex>,
        graph: Option<&KnowledgeGraph>,
        // Local recents, for the "Recently opened" inbox. `None` before a
        // folder is open, which simply means the node draws nothing.
        recent: Option<&crate::recent::RecentPapers>,
        // The paper open in the reader, so a concept rename, move or delete
        // edits its buffer rather than the file beneath it (#2095).
        open_paper: Option<&mut crate::session::PaperSession>,
    ) -> Option<MindmapAction> {
        use crate::mindmap_layout::Point;
        use crate::mindmap_view::{
            fit_zoom, parent_position, star_bounds, up_button_centre, CanvasLayout, CARD_SIZE,
            CENTRE_CARD_SIZE, UP_BUTTON_SIZE,
        };
        use crate::node_id::{Namespace, NodeId};

        // An equation open in the editor takes the page (2026-12-21).
        if let Some(r) = root {
            self.equation_delete_ui(ui, r);
            if self.equation.is_some() && self.equation_ui(ui, r) {
                return None;
            }
        }
        let equations = match root {
            Some(r) => self.equations(r),
            None => Vec::new(),
        };
        let mut equation_request: Option<(crate::entity::Classification, String)> = None;
        let mut equation_open: Option<String> = None;
        let mut equation_delete: Option<(String, String)> = None;
        let mut action = None;
        // Code reviews of the mounted code repositories (#844): collected
        // on a worker; repaint until the result is in.
        if self.poll_code_reviews(root) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
        let mut opened_review: Option<(std::path::PathBuf, String)> = None;

        // ── Breadcrumb ──────────────────────────────────────────────────
        let mut crumb_to: Option<Option<NodeId>> = None;
        let up = crate::runtime_graph::up_one_level(self.current.as_ref());
        // Up one level (maintainer direction, 2026-09-22): to the parent
        // concept, or to the top from a top-level one. Named once here, for
        // both the breadcrumb button and the parent card in the star (#283).
        let up_label = match &up {
            Some(Some(parent)) => crate::runtime_graph::concept(index, parent)
                .map(|c| c.title)
                .unwrap_or_else(|| parent.path.clone()),
            Some(None) => "the top".to_string(),
            None => String::new(),
        };
        // The parent as a drop target: its path, kind and title, when it is
        // one of the user's own concepts and a library is open.
        let up_target: Option<(String, EntityKind, String)> = match (&up, root) {
            (Some(Some(parent)), Some(_)) => crate::runtime_graph::concept(index, parent).and_then(|c| {
                parent_drop_kind(c.kind).map(|kind| (parent.path.clone(), kind, c.title.clone()))
            }),
            _ => None,
        };
        ui.horizontal(|ui| {
            crate::app::navigation_style(ui);
            let up_label = &up_label;
            if ui
                .add_enabled(up.is_some(), egui::Button::new("\u{2B06} Up"))
                .on_hover_text(format!("Up one level, to {up_label}"))
                .on_disabled_hover_text("Already at the top")
                .clicked()
            {
                crumb_to = up.clone();
            }
            ui.separator();
            if ui.link("Top").clicked() {
                crumb_to = Some(None);
            }
            if let Some(cur) = &self.current {
                for (id, title) in crate::runtime_graph::breadcrumb(index, cur) {
                    ui.label(">");
                    if ui.link(title).clicked() {
                        crumb_to = Some(Some(id));
                    }
                }
            }
            if root.is_none() {
                ui.weak("  (built-in corpus — open a Kovan folder on Home to add your own)");
            }
            if !self.message.is_empty() {
                ui.weak(&self.message);
            }
        });
        if let Some(to) = crumb_to {
            self.set_current(to);
        }

        // ── The star: cards, which ring cards are expanded, where all go ─
        let empty = std::collections::HashMap::new();
        let (centre, ring, fans) = {
            let entries = match root {
                Some(r) => self.bib.entries(r),
                None => &empty,
            };
            let (centre, ring) = Self::star_cards(index, entries, self.current.as_ref());
            let fans: Vec<Vec<StarCard>> = ring
                .iter()
                .map(|c| {
                    if !self.expanded.contains(&c.concept.id) {
                        return Vec::new();
                    }
                    crate::runtime_graph::children(index, Some(&c.concept.id))
                        .into_iter()
                        .map(|k| Self::card(index, entries, k))
                        .collect()
                })
                .collect();
            (centre, ring, fans)
        };
        // #285: the user's own hyperlinks sit on the ring beside the
        // sub-concepts, so the layout spaces them like any other card.
        // 2026-10-06: the concept tree's cross-links come first, read-only
        // and present with no folder open; a user link to the same node is
        // not drawn twice.
        let links: Vec<LinkCard> = {
            let mut links = match &self.current {
                Some(current) => curated_link_cards(index, current),
                None => Vec::new(),
            };
            if let (Some(r), Some(current)) = (root, self.current.clone()) {
                for mut l in self.links.hyperlinks(r, index, &current) {
                    // An equation's link card shows its title (2026-12-21).
                    if l.node.kind == crate::node_id::EntryKind::Equation {
                        l.label = format!("\u{2211} {}", equation_title(&equations, &l.node.path));
                    }
                    // A code card shows the item and its module (gh:#2178).
                    if l.node.kind == crate::node_id::EntryKind::Code {
                        l.label = l.node.path.rsplit('/').take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("::");
                    }
                    if !links.iter().any(|k| k.node == l.node) {
                        links.push(l);
                    }
                }
            }
            links
        };
        // #286, as corrected 2026-09-23: a relation from a paper is *not* a
        // card — it is listed on the right-click menu of the concept it is
        // attached to. Collected here for every concept the star draws, since
        // the menus are built inside the canvas closure.
        let linked_artifacts: std::collections::HashMap<String, Vec<LinkedArtifact>> = match root {
            Some(r) => std::iter::once(centre.as_ref())
                .chain(ring.iter().map(Some))
                .chain(fans.iter().flatten().map(Some))
                .flatten()
                .map(|c| {
                    let found = self.links.linked_artifacts_with_equations(r, index, &c.concept.id, &equations);
                    (c.concept.id.to_string(), found)
                })
                .filter(|(_, found)| !found.is_empty())
                .collect(),
            None => Default::default(),
        };
        // 2026-12-21: the equations filed under this concept are cards too,
        // after the link cards on the ring.
        let equation_cards: Vec<crate::equation::EquationEntry> = match root {
            Some(_) => equation_cards_for(
                &equations,
                self.current.as_ref(),
                centre.as_ref().and_then(|c| equation_kind(c.concept.kind)),
            ),
            None => Vec::new(),
        };
        let mut fan_sizes: Vec<usize> = fans.iter().map(Vec::len).collect();
        fan_sizes.extend(std::iter::repeat_n(0, links.len() + equation_cards.len()));
        // #283: the ring turns half a step when the parent card is shown, so
        // nothing sits in the corridor the dotted line and the Up button use.
        // 2026-10-14: the corpus root's 19 IAEA issues go in rows instead.
        let auto = auto_layout(self.current.as_ref(), &fan_sizes, up.is_some());
        let parent_at = up.is_some().then(|| parent_position(&auto));
        let up_button_at = up.is_some().then(|| up_button_centre(&auto));
        let here_key = star_key(&self.current);
        let placed = |card: &StarCard, auto: Point| {
            self.pinned
                .get(&(here_key.clone(), card.concept.id.to_string()))
                .copied()
                .unwrap_or(auto)
        };
        let mut cards: Vec<(&StarCard, Point, CardRole)> = Vec::new();
        if let Some(c) = &centre {
            cards.push((c, Point::new(0.0, 0.0), CardRole::Centre));
        }
        for (i, c) in ring.iter().enumerate() {
            cards.push((c, placed(c, auto.ring[i]), CardRole::Ring(i)));
        }
        for (i, fan) in fans.iter().enumerate() {
            for (k, c) in fan.iter().enumerate() {
                cards.push((c, placed(c, auto.fans[i][k]), CardRole::Fan(i, k)));
            }
        }
        // The link cards take the ring slots after the sub-concepts. They are
        // pinnable like any other card, keyed by their target's node id.
        let link_cards: Vec<(&LinkCard, Point)> = links
            .iter()
            .enumerate()
            .map(|(k, l)| {
                let auto = auto.ring[ring.len() + k];
                let pinned = self
                    .pinned
                    .get(&(here_key.clone(), l.node.to_string()))
                    .copied();
                (l, pinned.unwrap_or(auto))
            })
            .collect();
        // Equation cards take the ring slots after the links, pinnable by
        // their node id like any other card.
        let eq_cards: Vec<(&crate::equation::EquationEntry, Point)> = equation_cards
            .iter()
            .enumerate()
            .map(|(k, e)| {
                let auto = auto.ring[ring.len() + links.len() + k];
                let key = crate::node_id::NodeId::equation(&e.slug).to_string();
                (e, self.pinned.get(&(here_key.clone(), key)).copied().unwrap_or(auto))
            })
            .collect();
        let ring_points: Vec<Point> = cards
            .iter()
            .filter(|(_, _, r)| *r != CardRole::Centre)
            .map(|(_, p, _)| *p)
            .chain(link_cards.iter().map(|(_, p)| *p))
            .chain(eq_cards.iter().map(|(_, p)| *p))
            // The parent card is part of the map: Fit and the pan limits have
            // to know about it, or it sits outside where the view can go.
            .chain(parent_at)
            .collect();
        let bounds = star_bounds(centre.is_some(), &ring_points);
        let any_pinned_here = self.pinned.keys().any(|(c, _)| c == &here_key);

        // Where "Add subtopic" on the empty canvas goes: the top of the
        // user's library, or the library concept you are on. Not a corpus
        // topic (read-only; linking to one is a connection, #252).
        let canvas_subtopic_parent: Option<(String, String)> = match (&self.current, root) {
            (_, None) => None,
            (None, Some(_)) => Some((String::new(), "the top of your library".to_string())),
            (Some(id), Some(_)) => centre
                .as_ref()
                .filter(|c| {
                    c.concept.kind.accepts_subtopics() && id.namespace == Namespace::Library
                })
                .map(|c| (id.path.clone(), c.concept.title.clone())),
        };

        // What an equation added on the empty canvas is filed under: the
        // centre's kind (a project's equations are the project's).
        let canvas_equation_kind = centre
            .as_ref()
            .filter(|_| self.current.is_some())
            .and_then(|c| equation_kind(c.concept.kind))
            .unwrap_or(EntityKind::Topic);

        // ── Zoom controls ───────────────────────────────────────────────
        let vp = &mut self.viewport;
        let shown_zoom = vp.zoom.unwrap_or(vp.last_zoom.max(ZOOM_LIMITS.0));
        let mut unpin_all = false;
        let mut collapse_all = false;
        ui.horizontal(|ui| {
            crate::app::navigation_style(ui);
            ui.label("Zoom:");
            if ui.button(" − ").clicked() {
                vp.zoom = Some(shown_zoom / ZOOM_STEP);
            }
            if ui.button(" + ").clicked() {
                vp.zoom = Some(shown_zoom * ZOOM_STEP);
            }
            if ui.button("Fit").on_hover_text("Whole map in view").clicked() {
                vp.zoom = None;
                vp.recentre = true;
            }
            if ui.button("100 %").clicked() {
                vp.zoom = Some(1.0);
            }
            if ui
                .button("Re-centre")
                .on_hover_text("Put the current concept back in the middle")
                .clicked()
            {
                vp.recentre = true;
            }
            ui.label(format!("{:.0} %", 100.0 * shown_zoom));
            ui.separator();
            if ui
                .add_enabled(any_pinned_here, egui::Button::new("Reset nodes"))
                .on_hover_text("Put every card you dragged here back in its place")
                .clicked()
            {
                unpin_all = true;
            }
            if ui
                .add_enabled(fan_sizes.iter().any(|&m| m > 0), egui::Button::new("Collapse all"))
                .clicked()
            {
                collapse_all = true;
            }
            ui.separator();
            ui.label(
                egui::RichText::new(
                    "Drag the background or scroll to pan; drag a card to pin it, or onto another concept to move it there; Ctrl + scroll to zoom",
                )
                .size(bugis::style::type_scale::SUPPORTING)
                .weak(),
            );
        });

        // ── Viewport: which zoom, and whether to move the scroll offset ─
        let avail = ui.available_size();
        let viewport = (avail.x as f64, avail.y as f64);
        if self.centred_on.as_ref() != Some(&self.current) {
            self.centred_on = Some(self.current.clone());
            vp.recentre = true;
            vp.last_origin = None;
        }
        if vp.zoom.is_none() && viewport != vp.last_viewport {
            vp.recentre = true;
        }
        // While a card is dragged the fitted zoom holds still (2026-12-17):
        // refitting every frame as the map's extent changed rescaled the
        // map under the pointer, so the card it was being dropped on slid
        // away. It refits on the frame after the card is let go, so the
        // drop is judged against the cards as they were seen.
        let dragging_now = ui.ctx().dragged_id().is_some() || ui.ctx().drag_stopped_id().is_some();
        let held = (dragging_now && vp.last_zoom > 0.0).then_some(vp.last_zoom);
        let zoom = vp
            .zoom
            .or(held)
            .unwrap_or_else(|| fit_zoom(bounds, viewport))
            .clamp(ZOOM_LIMITS.0, ZOOM_LIMITS.1);
        if let Some(z) = vp.zoom.as_mut() {
            *z = z.clamp(ZOOM_LIMITS.0, ZOOM_LIMITS.1);
        }
        let canvas = CanvasLayout::new(bounds, zoom, viewport);
        // The centre of the star is the world origin, with or without a
        // centre card.
        let offset = if vp.recentre {
            vp.recentre = false;
            Some(canvas.offset_centring(Point::new(0.0, 0.0), viewport))
        } else if vp.last_zoom > 0.0 && zoom != vp.last_zoom {
            // Keep the world point at the middle of the view where it is.
            let before = CanvasLayout::new(bounds, vp.last_zoom, vp.last_viewport);
            let middle = before.to_world((
                vp.last_offset.0 + 0.5 * vp.last_viewport.0,
                vp.last_offset.1 + 0.5 * vp.last_viewport.1,
            ));
            Some(canvas.offset_centring(middle, viewport))
        } else {
            // The map's extent changed (a card dragged past the edge, a
            // branch expanded): shift the scroll by as much as the world
            // origin moved on the canvas, so nothing on screen jumps.
            vp.last_origin.filter(|o| *o != canvas.origin).map(|o| {
                (
                    (vp.last_offset.0 + canvas.origin.0 - o.0).max(0.0),
                    (vp.last_offset.1 + canvas.origin.1 - o.1).max(0.0),
                )
            })
        };

        // ── The canvas ──────────────────────────────────────────────────
        let mut area = egui::ScrollArea::both()
            .id_salt("mindmap-viewport")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .scroll_source(egui::scroll_area::ScrollSource::ALL);
        if let Some((x, y)) = offset {
            area = area.scroll_offset(egui::vec2(x as f32, y as f32));
        }
        let mut drilled: Option<NodeId> = None;
        // Set by the Up button or a double-click on the parent card (#283).
        let mut go_up = false;
        // A hyperlink the user asked to remove (#285).
        let mut remove_link: Option<crate::node_id::NodeId> = None;
        let mut opened_paper = None;
        // A followed link or linked artifact: a paper, or an artifact in one.
        let mut followed: Option<MindmapAction> = None;
        let mut opened_corpus: Option<String> = None;
        let mut literature_card_for = None;
        let mut reclassify_for = None;
        let mut newly_selected = None;
        let mut toggled: Option<NodeId> = None;
        let mut pin_moves: Vec<((String, String), Point)> = Vec::new();
        let mut unpin = None;
        let mut draft = self.subtopic_draft.take();
        let mut open_setup = false;
        let mut literature_draft = self.literature_draft.take();
        let mut website_request: Option<(String, bool)> = None;
        let mut rename_draft = self.rename_draft.take();
        let mut move_draft = self.move_draft.take();
        let mut delete_draft = self.delete_draft.take();
        // Drag and drop (2026-12-17): a card dropped on another concept.
        let mut dropped_on: Option<(DropMove, String)> = None;
        let mut hyperlink_draft = self.hyperlink_draft.take();
        let selected = self.selected.clone();
        let pinned = &self.pinned;
        let expanded = &self.expanded;
        let output = area.show(ui, |ui| {
            let (rect, background) = ui.allocate_exact_size(
                egui::vec2(canvas.size.0 as f32, canvas.size.1 as f32),
                egui::Sense::click(),
            );
            if background.clicked() {
                newly_selected = Some(None);
            }
            if let Some((parent, label)) = &canvas_subtopic_parent {
                background.context_menu(|ui| {
                    subtopic_menu_item(ui, parent, label, &mut draft);
                    equation_menu_item(ui, canvas_equation_kind, parent, label, &mut equation_request);
                });
            }

            let painter = ui.painter_at(rect);
            let at = |p: Point| {
                let (x, y) = canvas.to_canvas(p);
                rect.min + egui::vec2(x as f32, y as f32)
            };
            let z = zoom as f32;
            let card_size = egui::vec2(CARD_SIZE.0 as f32, CARD_SIZE.1 as f32) * z;
            let centre_size =
                egui::vec2(CENTRE_CARD_SIZE.0 as f32, CENTRE_CARD_SIZE.1 as f32) * z;

            // Connectors under the cards, centre to ring and ring to its fan:
            // smooth curves from edge to edge, the edges chosen by where the
            // two cards sit ([`crate::mindmap_view::connector`]).
            let stroke = egui::Stroke::new((1.5 * z).max(0.5), egui::Color32::from_gray(120));
            let ring_at: Vec<Point> = cards
                .iter()
                .filter_map(|(_, p, r)| matches!(r, CardRole::Ring(_)).then_some(*p))
                .collect();
            for (_, p, role) in &cards {
                let from = match role {
                    CardRole::Ring(_) if centre.is_some() => Point::new(0.0, 0.0),
                    CardRole::Fan(i, _) => ring_at[*i],
                    _ => continue,
                };
                let curve = if matches!(role, CardRole::Ring(_)) {
                    crate::mindmap_view::connector_from_centre(*p)
                } else {
                    crate::mindmap_view::connector(from, *p)
                };
                if let Some(curve) = curve {
                    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                        curve.map(at),
                        false,
                        egui::Color32::TRANSPARENT,
                        stroke,
                    ));
                }
            }
            // #285/#286: a link's connector is the same curve in the link
            // blue, so it reads as attached to this concept but not as one
            // of its sub-concepts.
            let link_stroke = egui::Stroke::new((1.5 * z).max(0.5), LINK_TEXT);
            for (_, p) in &link_cards {
                if let Some(curve) = crate::mindmap_view::connector_from_centre(*p) {
                    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                        curve.map(at),
                        false,
                        egui::Color32::TRANSPARENT,
                        link_stroke,
                    ));
                }
            }
            // gh:#2178: calls between the code cards drawn here, faint and
            // read-only, as Code Review's graph has them.
            if let Some(code) = &self.code {
                for (from, to) in &code.calls {
                    let found = |id| link_cards.iter().find(|(l, _)| &l.node == id);
                    let (Some((a, pa)), Some((b, pb))) = (found(from), found(to)) else {
                        continue;
                    };
                    let (pa, pb) = (at(*pa), at(*pb));
                    // Grey, so it does not read as one of the hyperlinks.
                    let call = egui::Stroke::new((1.0 * z).max(0.5), egui::Color32::from_gray(130));
                    painter.line_segment([pa, pb], call);
                    let middle = egui::Rect::from_center_size(pa + (pb - pa) * 0.5, egui::Vec2::splat(16.0 * z));
                    // The arrowhead points at the callee.
                    let along = (pb - pa).normalized() * 8.0 * z;
                    let side = egui::vec2(-along.y, along.x) * 0.6;
                    for wing in [side, -side] {
                        painter.line_segment([middle.center(), middle.center() - along + wing], call);
                    }
                    ui.interact(middle, ui.id().with(("code_call", &a.node, &b.node)), egui::Sense::hover())
                        .on_hover_text(format!("{} calls {}", a.label, b.label));
                }
            }
            let equation_stroke = egui::Stroke::new((1.5 * z).max(0.5), EQUATION_TEXT);
            for (_, p) in &eq_cards {
                if let Some(curve) = crate::mindmap_view::connector_from_centre(*p) {
                    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                        curve.map(at),
                        false,
                        egui::Color32::TRANSPARENT,
                        equation_stroke,
                    ));
                }
            }

            // ── "Up one level": the parent card (#283) ──────────────
            // Drawn before the concept cards so the dotted line passes under
            // anything it meets. Maintainer, 2026-09-23: "a purple node with
            // an up button that allows user to go up one level, this will be
            // connected to central node in dotted line with an up button
            // within a box on the dotted line. double clicking brings us to
            // that level."
            if let (Some(parent), Some(button)) = (parent_at, up_button_at) {
                // Purple, and deliberately not one of `color_for`'s kinds:
                // this card is not a concept, it is where you came from. The
                // nearest neighbour on the palette is the projects' light
                // lilac, so this one is darker and more saturated.
                let purple = egui::Color32::from_rgb(150, 110, 210);
                let rounding = 6.0 * z;

                let line = [
                    at(Point::new(0.0, -0.5 * CARD_SIZE.1)),
                    at(Point::new(parent.x, parent.y + 0.5 * CARD_SIZE.1)),
                ];
                painter.extend(egui::Shape::dashed_line(
                    &line,
                    egui::Stroke::new((1.5 * z).max(0.5), purple),
                    (10.0 * z).max(2.0),
                    (7.0 * z).max(2.0),
                ));

                // The Up button, in its own box on that line.
                let b = egui::Rect::from_center_size(
                    at(button),
                    egui::vec2(UP_BUTTON_SIZE.0 as f32, UP_BUTTON_SIZE.1 as f32) * z,
                );
                let br = ui
                    .interact(b, ui.id().with("mindmap-up-button"), egui::Sense::click())
                    .on_hover_text(format!("Up one level, to {up_label}"));
                painter.rect_filled(b, rounding, ui.visuals().extreme_bg_color);
                painter.rect_stroke(
                    b,
                    rounding,
                    egui::Stroke::new((1.5 * z).max(0.5), purple),
                    egui::StrokeKind::Middle,
                );
                painter.text(
                    b.center(),
                    egui::Align2::CENTER_CENTER,
                    "\u{2B06}",
                    egui::FontId::proportional((CARD_FONT_SIZE * zoom) as f32),
                    purple,
                );
                if br.clicked() {
                    go_up = true;
                }

                // The card itself, painted like a concept card so it reads as
                // part of the same map, and double-clicked like one to travel.
                let r = egui::Rect::from_center_size(at(parent), card_size);
                let resp = ui
                    .interact(r, ui.id().with("mindmap-up-card"), egui::Sense::click())
                    .on_hover_text(format!("Double-click to go up to {up_label}"));
                painter.rect_filled(r, rounding, purple.gamma_multiply(0.25));
                painter.rect_filled(
                    egui::Rect::from_min_max(r.min, egui::pos2(r.min.x + 6.0 * z, r.max.y)),
                    egui::CornerRadius {
                        nw: rounding as u8,
                        sw: rounding as u8,
                        ne: 0,
                        se: 0,
                    },
                    purple,
                );
                painter.rect_stroke(
                    r,
                    rounding,
                    egui::Stroke::new((1.2 * z).max(0.5), purple),
                    egui::StrokeKind::Middle,
                );
                let text = painter.with_clip_rect(r.shrink(3.0 * z));
                let left = r.min.x + 12.0 * z;
                text.text(
                    egui::pos2(left, r.center().y - 8.0 * z),
                    egui::Align2::LEFT_CENTER,
                    &up_label,
                    egui::FontId::proportional((CARD_FONT_SIZE * zoom) as f32),
                    ui.visuals().strong_text_color(),
                );
                text.text(
                    egui::pos2(left, r.center().y + 12.0 * z),
                    egui::Align2::LEFT_CENTER,
                    "\u{2B06} up one level",
                    egui::FontId::proportional((CARD_DETAIL_FONT_SIZE * zoom) as f32),
                    ui.visuals().weak_text_color(),
                );
                if resp.double_clicked() {
                    go_up = true;
                }
            }

            // Every user concept card this frame, as a place to drop a
            // dragged card; and the card being dragged, if any.
            let mut targets: Vec<(egui::Rect, String, EntityKind, String)> = Vec::new();
            // The purple parent card is a drop target too (maintainer,
            // 2026-12-17): a concept dropped on it moves up under that
            // parent, through the same highlight, confirmation and
            // `concept_ops` Move as a drop on a green card. Only the user's
            // own topics and projects; the corpus stays read-only.
            if let (Some(parent), Some((path, kind, title))) = (parent_at, up_target.as_ref()) {
                targets.push((egui::Rect::from_center_size(at(parent), card_size), path.clone(), *kind, title.clone()));
            }
            let mut dragging: Option<(String, EntityKind, String, String, bool)> = None;
            for (c, p, role) in &cards {
                let concept = &c.concept;
                let id = concept.id.to_string();
                let r = if *role == CardRole::Centre {
                    egui::Rect::from_center_size(at(*p), centre_size)
                } else {
                    egui::Rect::from_center_size(at(*p), card_size)
                };
                let sense = if *role == CardRole::Centre {
                    egui::Sense::click()
                } else {
                    egui::Sense::click_and_drag()
                };
                let resp = ui.interact(r, ui.id().with(("mindmap-card", &id)), sense);
                let colour = Self::color_for(concept.kind);
                let is_selected = selected.as_deref() == Some(id.as_str());
                let is_pinned = pinned.contains_key(&(here_key.clone(), id.clone()));
                let rounding = 6.0 * z;

                // The card: fill, colour strip, border, title, counts.
                painter.rect_filled(r, rounding, colour.gamma_multiply(0.25));
                painter.rect_filled(
                    egui::Rect::from_min_max(r.min, egui::pos2(r.min.x + 6.0 * z, r.max.y)),
                    egui::CornerRadius {
                        nw: rounding as u8,
                        sw: rounding as u8,
                        ne: 0,
                        se: 0,
                    },
                    colour,
                );
                let edge = if is_selected {
                    egui::Stroke::new((2.5 * z).max(1.0), egui::Color32::WHITE)
                } else {
                    let w = if *role == CardRole::Centre { 2.5 } else { 1.2 };
                    egui::Stroke::new((w * z).max(0.5), colour)
                };
                painter.rect_stroke(r, rounding, edge, egui::StrokeKind::Middle);
                let text = painter.with_clip_rect(r.shrink(3.0 * z));
                let left = r.min.x + 12.0 * z;
                // The centre card's title is larger and wraps onto two lines;
                // its counts sit on the bottom edge.
                let counts_y = if *role == CardRole::Centre {
                    let galley = text.layout(
                        concept.title.to_string(),
                        egui::FontId::proportional((CENTRE_FONT_SIZE * zoom) as f32),
                        ui.visuals().strong_text_color(),
                        r.max.x - left - 8.0 * z,
                    );
                    text.galley(
                        egui::pos2(left, r.min.y + 6.0 * z),
                        galley,
                        ui.visuals().strong_text_color(),
                    );
                    r.max.y - 10.0 * z
                } else {
                    text.text(
                        egui::pos2(left, r.center().y - 8.0 * z),
                        egui::Align2::LEFT_CENTER,
                        &concept.title,
                        egui::FontId::proportional((CARD_FONT_SIZE * zoom) as f32),
                        ui.visuals().strong_text_color(),
                    );
                    r.center().y + 12.0 * z
                };
                let mut counts = format!("\u{1F4C4} {}", c.citations.len());
                if concept.sub_concepts > 0 {
                    counts.push_str(&format!("   \u{2937} {}", concept.sub_concepts));
                }
                if is_pinned {
                    counts.push_str("   \u{1F4CC}");
                }
                text.text(
                    egui::pos2(left, counts_y),
                    egui::Align2::LEFT_CENTER,
                    counts,
                    egui::FontId::proportional((CARD_DETAIL_FONT_SIZE * zoom) as f32),
                    ui.visuals().weak_text_color(),
                );

                // Expand/collapse toggle on ring cards with sub-concepts.
                if let CardRole::Ring(_) = role {
                    if concept.sub_concepts > 0 {
                        let open = expanded.contains(&concept.id);
                        let t = egui::Rect::from_center_size(
                            egui::pos2(r.max.x - 12.0 * z, r.center().y),
                            egui::vec2(18.0, 18.0) * z,
                        );
                        let tr = ui
                            .interact(
                                t,
                                ui.id().with(("mindmap-toggle", &id)),
                                egui::Sense::click(),
                            )
                            .on_hover_text(if open {
                                "Collapse"
                            } else {
                                "Show sub-concepts here"
                            });
                        text.text(
                            t.center(),
                            egui::Align2::CENTER_CENTER,
                            if open { "\u{25BE}" } else { "\u{25B8}" },
                            egui::FontId::proportional((1.1 * CARD_FONT_SIZE * zoom) as f32),
                            ui.visuals().strong_text_color(),
                        );
                        if tr.clicked() {
                            toggled = Some(concept.id.clone());
                        }
                    }
                }

                let resp = resp.on_hover_ui(|ui| citations_hover(ui, &concept.title, &c.citations));
                if resp.clicked() {
                    newly_selected = Some(Some(id.clone()));
                }
                if resp.double_clicked() {
                    drilled = Some(concept.id.clone());
                }
                if resp.dragged() {
                    let d = resp.drag_delta() / z;
                    pin_moves.push((
                        (here_key.clone(), id.clone()),
                        Point::new(p.x + d.x as f64, p.y + d.y as f64),
                    ));
                }
                // Drag and drop: the user's own concepts can be moved, and
                // moved under (the corpus is read-only).
                let user_kind = match concept.kind {
                    crate::runtime_graph::ConceptKind::Topic => Some(EntityKind::Topic),
                    crate::runtime_graph::ConceptKind::Project => Some(EntityKind::Project),
                    _ => None,
                };
                if let (Some(kind), true) = (user_kind, root.is_some()) {
                    targets.push((r, concept.id.path.clone(), kind, concept.title.clone()));
                    if *role != CardRole::Centre && (resp.dragged() || resp.drag_stopped()) {
                        dragging = Some((
                            concept.id.path.clone(),
                            kind,
                            concept.title.clone(),
                            id.clone(),
                            resp.drag_stopped(),
                        ));
                    }
                }
                resp.context_menu(|ui| {
                    ui.strong(&concept.title);
                    if concept.kind == crate::runtime_graph::ConceptKind::CorpusTopic {
                        ui.weak("built-in corpus (read-only)");
                    }
                    ui.separator();
                    match citations_menu(
                        ui,
                        &c.citations,
                        &[CitationAction::LiteratureCard, CitationAction::Reclassify],
                    ) {
                        Some(CitationPick::Open(k)) => opened_paper = Some(k),
                        Some(CitationPick::OpenCorpus(k)) => opened_corpus = Some(k),
                        Some(CitationPick::Action(CitationAction::LiteratureCard, k)) => {
                            literature_card_for = Some(k)
                        }
                        Some(CitationPick::Action(CitationAction::Reclassify, k)) => {
                            reclassify_for = Some(k)
                        }
                        None => {}
                    }
                    // #286, as corrected 2026-09-23: "artifacts should live
                    // in the right click when i right click a box". One entry
                    // per relation attached to this concept; opening one opens
                    // the paper it belongs to, the same as a citation.
                    if let Some(linked) = linked_artifacts.get(&id) {
                        ui.separator();
                        ui.weak(format!("{} linked artifact(s)", linked.len()));
                        for a in linked {
                            if ui
                                .button(format!("\u{1F517} {}", a.label))
                                .on_hover_text(format!("{} \u{2014} opens the paper at it", a.kind))
                                .clicked()
                            {
                                followed = Some(linked_artifact_action(a));
                                ui.close();
                            }
                        }
                    }
                    // #844: the code reviews tied to this concept in the
                    // folder's mounted code repositories, beside its
                    // literature artefacts. Opening one opens Code Review
                    // at that entry.
                    let reviews = crate::code_review_artifacts::for_concept(&self.code_reviews, &concept.id);
                    if !reviews.is_empty() {
                        ui.separator();
                        ui.weak(format!("{} code review(s)", reviews.len()));
                        for a in reviews {
                            if ui.button(a.label()).on_hover_text(a.detail()).clicked() {
                                opened_review = Some((a.repo_dir.clone(), a.entry.clone()));
                                ui.close();
                            }
                        }
                    }
                    ui.separator();
                    if ui.button("Go here").clicked() {
                        drilled = Some(concept.id.clone());
                        ui.close();
                    }
                    // #285. Offered on every concept, corpus included: the
                    // link is recorded in the *user's* own
                    // `mindmap/connections.toml`, so linking from a built-in
                    // topic changes nothing that is read-only.
                    if root.is_some() {
                        hyperlink_menu_item(ui, &concept.id, &concept.title, &mut hyperlink_draft);
                    }
                    if concept.kind.accepts_subtopics() {
                        if root.is_some() {
                            subtopic_menu_item(ui, &concept.id.path, &concept.title, &mut draft);
                            literature_menu_item(
                                ui,
                                &concept.id.path,
                                &concept.title,
                                &mut literature_draft,
                            );
                            website_menu_item(
                                ui,
                                &concept.id.path,
                                &concept.title,
                                concept.kind == crate::runtime_graph::ConceptKind::Project,
                                &mut website_request,
                            );
                            // 2026-12-21: equations, written and listed here.
                            if let Some(k) = equation_kind(concept.kind) {
                                equation_menu_item(ui, k, &concept.id.path, &concept.title, &mut equation_request);
                                let here = crate::equation::under(&equations, k, &concept.id.path);
                                if !here.is_empty() {
                                    ui.weak(format!("{} equation(s)", here.len()));
                                    for e in here {
                                        if ui.button(format!("\u{2211} {}", e.title)).on_hover_text("open it in the equation editor").clicked() {
                                            equation_open = Some(e.slug.clone());
                                            ui.close();
                                        }
                                    }
                                }
                            }
                            // CRUD, for the user's own concepts only — the
                            // corpus is immutable.
                            if let (Some(index), Some(entity_kind)) = (
                                index,
                                match concept.kind {
                                    crate::runtime_graph::ConceptKind::Topic => {
                                        Some(EntityKind::Topic)
                                    }
                                    crate::runtime_graph::ConceptKind::Project => {
                                        Some(EntityKind::Project)
                                    }
                                    _ => None,
                                },
                            ) {
                                let _ = index;
                                ui.separator();
                                concept_crud_items(
                                    ui,
                                    &concept.id.path,
                                    &concept.title,
                                    entity_kind,
                                    &mut rename_draft,
                                    &mut move_draft,
                                    &mut delete_draft,
                                );
                            }
                        } else if setup_prompt_item(ui) {
                            open_setup = true;
                        }
                    }
                    if is_pinned && ui.button("Unpin").clicked() {
                        unpin = Some((here_key.clone(), id.clone()));
                        ui.close();
                    }
                });
            }

            // ── Drop target: highlighted while dragging, taken on release ──
            if let (Some((path, kind, title, card, released)), Some(pointer)) =
                (&dragging, ui.ctx().pointer_latest_pos())
            {
                if let Some((r, parent, _, parent_title)) = drop_target(&targets, pointer, path, *kind) {
                    let accent = ui.visuals().selection.bg_fill;
                    painter.rect_stroke(
                        r.expand(4.0 * z),
                        8.0 * z,
                        egui::Stroke::new((3.0 * z).max(1.5), accent),
                        egui::StrokeKind::Outside,
                    );
                    painter.text(
                        egui::pos2(r.center().x, r.min.y - 8.0 * z),
                        egui::Align2::CENTER_BOTTOM,
                        format!("move here: under {parent_title}"),
                        egui::FontId::proportional(bugis::style::type_scale::METADATA),
                        accent,
                    );
                    if *released {
                        dropped_on = Some((
                            DropMove {
                                path: path.clone(),
                                kind: *kind,
                                title: title.clone(),
                                new_parent: parent.clone(),
                                parent_title: parent_title.clone(),
                            },
                            card.clone(),
                        ));
                    }
                }
            }

            // ── Link cards (#285, #286) ─────────────────────────────
            // "light blue boxes with dark blue underlined text, just like
            // hyperlinks in markdown or wikipedia" (maintainer, 2026-09-23).
            for (link, p) in &link_cards {
                let key = link.node.to_string();
                let r = egui::Rect::from_center_size(at(*p), card_size);
                let resp = ui.interact(
                    r,
                    ui.id().with(("mindmap-link", &key)),
                    egui::Sense::click_and_drag(),
                );
                let rounding = 6.0 * z;
                painter.rect_filled(r, rounding, LINK_FILL);
                painter.rect_stroke(
                    r,
                    rounding,
                    egui::Stroke::new((1.2 * z).max(0.5), LINK_TEXT),
                    egui::StrokeKind::Middle,
                );
                let text = painter.with_clip_rect(r.shrink(3.0 * z));
                let left = r.min.x + 12.0 * z;
                let drawn = text.text(
                    egui::pos2(left, r.center().y - 8.0 * z),
                    egui::Align2::LEFT_CENTER,
                    &link.label,
                    egui::FontId::proportional((CARD_FONT_SIZE * zoom) as f32),
                    LINK_TEXT,
                );
                // The underline is what makes it read as a link rather than
                // as a blue card; drawn from the text's own box so it is
                // exactly as wide as the text at any zoom.
                text.line_segment(
                    [
                        egui::pos2(drawn.min.x, drawn.max.y),
                        egui::pos2(drawn.max.x, drawn.max.y),
                    ],
                    egui::Stroke::new((1.0 * z).max(0.5), LINK_TEXT),
                );
                // gh:#2178: a code item is followed into Code Review; one the
                // source no longer has stays, marked, until the link goes.
                let is_code = link.node.kind == crate::node_id::EntryKind::Code;
                let places: Vec<crate::mindmap_code::CodePlace> = match (&self.code, is_code) {
                    (Some(code), true) => code.places(&link.node).to_vec(),
                    _ => Vec::new(),
                };
                let missing = is_code && self.code.is_some() && places.is_empty();
                let detail = match (is_code, places.len()) {
                    _ if missing => "missing: not in the source".to_string(),
                    (true, 0 | 1) => "code".to_string(),
                    (true, n) => format!("code, in {n} places"),
                    (false, _) if link.origin.user_editable() => "\u{1F517} hyperlink".to_string(),
                    (false, _) => "\u{1F517} cross-link (built-in)".to_string(),
                };
                text.text(
                    egui::pos2(left, r.center().y + 12.0 * z),
                    egui::Align2::LEFT_CENTER,
                    detail,
                    egui::FontId::proportional((CARD_DETAIL_FONT_SIZE * zoom) as f32),
                    if missing { egui::Color32::from_rgb(204, 72, 60) } else { LINK_TEXT.gamma_multiply(0.75) },
                );
                let open = |place: &crate::mindmap_code::CodePlace| MindmapAction::OpenCodeReview {
                    repo_dir: place.repo_dir.clone(),
                    entry: place.entry.clone(),
                };

                let mut hover = link.node.to_string();
                for place in &places {
                    hover.push('\n');
                    hover.push_str(&place.entry);
                }
                let resp = resp.on_hover_text(format!("{hover}\ndouble-click to follow"));
                if resp.double_clicked() {
                    match &link.target {
                        LinkTarget::Concept(id) => drilled = Some(id.clone()),
                        LinkTarget::Code(_) => followed = places.first().map(open),
                        other => followed = follow_action(other),
                    }
                }
                if resp.dragged() {
                    let d = resp.drag_delta() / z;
                    pin_moves.push((
                        (here_key.clone(), key.clone()),
                        Point::new(p.x + d.x as f64, p.y + d.y as f64),
                    ));
                }
                resp.context_menu(|ui| {
                    ui.strong(&link.label);
                    ui.weak(link.node.to_string());
                    ui.separator();
                    if places.len() > 1 {
                        for place in &places {
                            if ui.button(format!("Open {}", place.entry)).clicked() {
                                followed = Some(open(place));
                                ui.close();
                            }
                        }
                    } else if ui.add_enabled(!missing, egui::Button::new("Follow")).clicked() {
                        match &link.target {
                            LinkTarget::Concept(id) => drilled = Some(id.clone()),
                            LinkTarget::Code(_) => followed = places.first().map(open),
                            other => followed = follow_action(other),
                        }
                        ui.close();
                    }
                    if !link.origin.user_editable() {
                        ui.weak("built-in cross-link (read-only)");
                    } else if ui.button("Remove hyperlink").clicked() {
                        remove_link = Some(link.node.clone());
                        ui.close();
                    }
                });
            }

            // ── Equation cards (2026-12-21) ─────────────────────────
            // Double-click (or "Edit equation") opens the equation editor.
            for (eq, p) in &eq_cards {
                let node = crate::node_id::NodeId::equation(&eq.slug);
                let key = node.to_string();
                let r = egui::Rect::from_center_size(at(*p), card_size);
                let resp = ui.interact(r, ui.id().with(("mindmap-equation", &key)), egui::Sense::click_and_drag());
                let rounding = 6.0 * z;
                painter.rect_filled(r, rounding, EQUATION_FILL);
                painter.rect_stroke(r, rounding, egui::Stroke::new((1.2 * z).max(0.5), EQUATION_TEXT), egui::StrokeKind::Middle);
                let text = painter.with_clip_rect(r.shrink(3.0 * z));
                let left = r.min.x + 12.0 * z;
                text.text(
                    egui::pos2(left, r.center().y - 8.0 * z),
                    egui::Align2::LEFT_CENTER,
                    format!("\u{2211} {}", eq.title),
                    egui::FontId::proportional((CARD_FONT_SIZE * zoom) as f32),
                    EQUATION_TEXT,
                );
                text.text(
                    egui::pos2(left, r.center().y + 12.0 * z),
                    egui::Align2::LEFT_CENTER,
                    "equation",
                    egui::FontId::proportional((CARD_DETAIL_FONT_SIZE * zoom) as f32),
                    EQUATION_TEXT.gamma_multiply(0.75),
                );
                let resp = resp.on_hover_text(format!("{}.tex\ndouble-click to edit", eq.slug));
                if resp.double_clicked() {
                    equation_open = Some(eq.slug.clone());
                }
                if resp.dragged() {
                    let d = resp.drag_delta() / z;
                    pin_moves.push(((here_key.clone(), key.clone()), Point::new(p.x + d.x as f64, p.y + d.y as f64)));
                }
                resp.context_menu(|ui| {
                    ui.strong(&eq.title);
                    ui.weak(format!("equations/{}/", eq.slug));
                    ui.separator();
                    if ui.button("Edit equation").clicked() {
                        equation_open = Some(eq.slug.clone());
                        ui.close();
                    }
                    if ui.button("Delete equation\u{2026}").on_hover_text("delete its folder and its connections (asks first)").clicked() {
                        equation_delete = Some((eq.slug.clone(), eq.title.clone()));
                        ui.close();
                    }
                });
            }
        });
        let vp = &mut self.viewport;
        vp.last_zoom = zoom;
        vp.last_offset = (output.state.offset.x as f64, output.state.offset.y as f64);
        vp.last_viewport = viewport;
        vp.last_origin = Some(canvas.origin);

        // Ctrl + scroll over the map zooms it (egui reports a zoom delta, not
        // a scroll, so it does not also pan).
        // A pinch has no hover position on a touch screen: take the point
        // between the fingers instead (2026-10-06).
        let pinch_here = ui.input(|i| i.multi_touch()).is_some_and(|t| output.inner_rect.contains(t.center_pos));
        if pinch_here || ui.rect_contains_pointer(output.inner_rect) {
            let factor = ui.input(|i| i.zoom_delta()) as f64;
            if factor != 1.0 {
                vp.zoom = Some((zoom * factor).clamp(ZOOM_LIMITS.0, ZOOM_LIMITS.1));
            }
        }

        // ── Apply this frame's interaction ──────────────────────────────
        if let Some((classification, under)) = equation_request {
            self.new_equation(classification, under);
        }
        if let (Some(slug), Some(r)) = (equation_open, root) {
            self.open_equation(r, &slug);
        }
        if let (Some((slug, title)), Some(r)) = (equation_delete, root) {
            self.ask_delete_equation(r, &slug, &title);
        }
        self.subtopic_draft = draft;
        self.literature_draft = literature_draft;
        if let Some((concept, project)) = website_request {
            action = Some(MindmapAction::IngestWebsite { concept, project });
        }
        self.rename_draft = rename_draft;
        self.move_draft = move_draft;
        self.delete_draft = delete_draft;
        if let Some((drop, card)) = dropped_on {
            // The card goes back to its place until the move is confirmed;
            // left pinned, it would sit on top of the card it was dropped on.
            self.pinned.remove(&(here_key.clone(), card));
            self.drop_draft = Some(drop);
        }
        self.hyperlink_draft = hyperlink_draft;
        if let Some(sel) = newly_selected {
            self.selected = sel;
        }
        for (key, p) in pin_moves {
            self.pinned.insert(key, p);
        }
        if let Some(key) = unpin {
            self.pinned.remove(&key);
        }
        if unpin_all {
            self.pinned.retain(|(c, _), _| c != &here_key);
        }
        if collapse_all {
            self.expanded.clear();
        }
        if let Some(id) = toggled {
            if !self.expanded.remove(&id) {
                self.expanded.insert(id);
            }
        }
        // The dialog is the only source of a create request now: the menu
        // entry only arms the draft (see `subtopic_menu_item`).
        if self.literature_dialog_ui(ui, root, index) {
            action = Some(MindmapAction::KnowledgeChanged);
        }
        if let (Some(root), Some(index)) = (root, index) {
            if self.concept_ops_ui(ui, root, index, open_paper) {
                action = Some(MindmapAction::KnowledgeChanged);
            }
        }
        if self.hyperlink_dialog_ui(ui, root, index) {
            action = Some(MindmapAction::KnowledgeChanged);
        }
        let create_subtopic_req = self.subtopic_dialog_ui(ui);
        if let (Some((parent, name, kind)), Some(root), Some(index)) =
            (create_subtopic_req, root, index)
        {
            match create_subtopic(root, index, &parent, &name, kind) {
                Ok(()) => {
                    self.message = format!("added {name:?}");
                    // Without this the entity is written and nothing draws
                    // it: every view reads the shared index, which still
                    // predates the new node.
                    action = Some(MindmapAction::KnowledgeChanged);
                }
                Err(e) => self.message = format!("could not add subtopic: {e}"),
            }
        }
        if let (Some(index), true) = (index, self.showing_unsorted_inbox()) {
            if let Some(citekey) = self.unsorted_inbox_ui(ui, root, index) {
                action = Some(MindmapAction::SortPaper(citekey));
            }
        }
        // A click in Recently opened OPENS the paper rather than filing it:
        // this inbox is a way back to what you were reading, not a sorting
        // queue.
        if let (Some(index), Some(recent), true) = (index, recent, self.showing_recent_inbox()) {
            if let Some(citekey) = self.recent_inbox_ui(ui, root, index, recent) {
                action = Some(MindmapAction::OpenPaper(citekey));
            }
        }
        if let Some(citekey) = literature_card_for {
            self.selected = Some(graph::paper_node(&citekey));
        }
        // #283: the Up button on the dotted line, or a double-click on the
        // purple card. `up` is `Some(None)` when the level above is the top.
        if go_up {
            if let Some(target) = up.clone() {
                self.set_current(target);
            }
        }
        if let Some(target) = remove_link {
            match (root, self.current.clone()) {
                (Some(root), Some(current)) => {
                    match crate::connections::remove(root, &current, &target) {
                        Ok(true) => {
                            self.message = "link removed".to_string();
                            action = Some(MindmapAction::KnowledgeChanged);
                        }
                        Ok(false) => self.message = "that link is already gone".to_string(),
                        Err(e) => self.message = format!("could not remove the link: {e}"),
                    }
                }
                _ => self.message = "no library open".to_string(),
            }
        }
        if let Some(id) = drilled {
            self.set_current(Some(id));
        }
        if let Some(citekey) = opened_paper {
            action = Some(MindmapAction::OpenPaper(citekey));
        }
        if let Some(follow) = followed {
            action = Some(follow);
        }
        if let Some((repo_dir, entry)) = opened_review {
            action = Some(MindmapAction::OpenCodeReview { repo_dir, entry });
        }
        if let Some(id) = opened_corpus {
            action = Some(MindmapAction::OpenCorpusLiterature(id));
        }
        if let Some(citekey) = reclassify_for {
            action = Some(MindmapAction::SortPaper(citekey));
        }
        if open_setup {
            action = Some(MindmapAction::OpenSetup);
        }

        if let (Some(root), Some(index), Some(graph)) = (root, index, graph) {
            self.literature_card_ui(ui, root, index, graph);
        }

        action
    }

    /// The "new subtopic" dialog, shown while a subtopic draft is armed.
    ///
    /// A real window rather than an entry inside the right-click menu, for
    /// the focus reason recorded on [`subtopic_menu_item`]. Returns
    /// `Some((parent_path, name))` on the frame Create is pressed.
    /// The "Add hyperlink…" picker (#285).
    ///
    /// **The same fuzzy finder as everywhere else** (maintainer, 2026-09-23:
    /// "hyperlink addition ui should be the same fuzzyfinder"), over
    /// [`crate::autocomplete::library_candidates`] restricted to topics and
    /// projects — not [`crate::collection_picker::rank`], which sees only
    /// the user's own library. The maintainer's own example links a user
    /// topic to "the NJOY entry within the code corpus", and a corpus node
    /// is exactly what `rank` cannot offer.
    ///
    /// Returns `true` on the frame a link is recorded, so the caller
    /// rebuilds the shared knowledge and the new card is drawn at once
    /// rather than after a restart (#286).
    fn hyperlink_dialog_ui(
        &mut self,
        ui: &mut egui::Ui,
        root: Option<&KovanRoot>,
        index: Option<&KnowledgeIndex>,
    ) -> bool {
        use crate::autocomplete::{library_candidates, CandidateKind};
        let Some((source, query)) = self.hyperlink_draft.clone() else {
            return false;
        };
        let (Some(root), Some(index)) = (root, index) else {
            // No library open: nowhere to record it. Drop the draft rather
            // than leaving a dialog that cannot succeed.
            self.hyperlink_draft = None;
            return false;
        };

        let mut text = query;
        let mut close = false;
        let mut added = false;
        let source_label = crate::runtime_graph::concept(Some(index), &source)
            .map(|c| c.title)
            .unwrap_or_else(|| source.path.clone());

        picker_window("Add hyperlink", ui.ctx())
            .show(ui.ctx(), |ui| {
                ui.label(format!("Link {source_label} to:"));
                let field = ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .hint_text("search topics, projects, equations and code\u{2026}")
                        .desired_width(f32::INFINITY),
                );
                if !field.has_focus() && text.is_empty() {
                    field.request_focus();
                }
                ui.separator();
                let candidates = library_candidates(
                    root,
                    index,
                    &text,
                    // 2026-12-21: an equation can be linked to as well.
                    &[CandidateKind::Topic, CandidateKind::Project, CandidateKind::Equation],
                );
                egui::ScrollArea::vertical()
                    .max_height(picker_list_height(ui, 40.0))
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        // gh:#2178: functions and types of the mounted code.
                        let code = self.code.as_ref().map(|c| c.search(&text, 20)).unwrap_or_default();
                        if candidates.is_empty() && code.is_empty() {
                            ui.weak("no matches");
                        }
                        for target in &code {
                            let name = target.rust_path().unwrap_or_else(|| target.path.clone());
                            if ui.small_button(format!("code: {name}")).clicked() {
                                match crate::connections::add(root, &source, target) {
                                    Ok(()) => {
                                        self.message = format!("linked {source_label} to {name}");
                                        added = true;
                                    }
                                    Err(e) => self.message = format!("could not link: {e}"),
                                }
                                close = true;
                            }
                        }
                        for c in &candidates {
                            let Some(target) = candidate_node_id(&c.node) else {
                                continue;
                            };
                            if target == source {
                                continue; // a node cannot link to itself
                            }
                            if ui
                                .small_button(format!(
                                    "\u{1F517} {}  \u{2014}  {}",
                                    c.candidate.label, c.candidate.detail
                                ))
                                .clicked()
                            {
                                match crate::connections::add(root, &source, &target) {
                                    Ok(()) => {
                                        self.message = format!(
                                            "linked {source_label} to {}",
                                            c.candidate.label
                                        );
                                        added = true;
                                    }
                                    Err(e) => self.message = format!("could not link: {e}"),
                                }
                                close = true;
                            }
                        }
                    });
                ui.separator();
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });

        if close {
            self.hyperlink_draft = None;
        } else {
            self.hyperlink_draft = Some((source, text));
        }
        added
    }

    fn subtopic_dialog_ui(&mut self, ui: &mut egui::Ui) -> Option<(String, String, EntityKind)> {
        let Some((parent, text, kind)) = &mut self.subtopic_draft else {
            return None;
        };
        let parent = parent.clone();
        let kind = *kind;
        let mut request = None;
        let mut cancel = false;
        let under = if parent.is_empty() {
            "the top of your library".to_string()
        } else {
            parent.clone()
        };
        let what = match kind {
            EntityKind::Project => "project",
            _ => "subtopic",
        };
        egui::Window::new(format!("New {what}"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ui.ctx(), |ui| {
                ui.label(format!("Under {under}:"));
                let field = ui.add(
                    egui::TextEdit::singleline(text)
                        .hint_text("name")
                        .desired_width(280.0),
                );
                // Focus it on the frame the dialog appears, so the name can
                // be typed without a click first.
                if !field.has_focus() && text.is_empty() {
                    field.request_focus();
                }
                let submitted = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    let named = !text.trim().is_empty();
                    if (ui.add_enabled(named, egui::Button::new("Create")).clicked()
                        || (submitted && named))
                        && named
                    {
                        request = Some((parent.clone(), text.clone(), kind));
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if request.is_some() || cancel {
            self.subtopic_draft = None;
        }
        request
    }

    /// The Rename / Move / Delete dialogs, and the transactional rewrite
    /// behind them ([`crate::concept_ops`]).
    ///
    /// Returns `true` on the frame an operation is applied, so the caller
    /// rebuilds the shared index.
    ///
    /// Each one **plans first**. A plan reads the whole library and writes
    /// nothing, so an operation that cannot be computed — a name that
    /// slugifies to nothing, a destination already taken, a move into a
    /// concept's own subtree — reports that with the library untouched. It
    /// also yields the counts the delete confirmation shows, which is the
    /// difference between "delete this" and "delete this, 3 sub-concepts and
    /// 12 references".
    fn concept_ops_ui(
        &mut self,
        ui: &mut egui::Ui,
        root: &KovanRoot,
        index: &KnowledgeIndex,
        open_paper: Option<&mut crate::session::PaperSession>,
    ) -> bool {
        use crate::concept_ops::{apply_with_session, plan_with_session, ConceptOp};
        let mut done = false;
        let mut open_paper = open_paper;
        let mut run = |me: &mut Self, path: &str, kind: EntityKind, op: ConceptOp| {
            let is_delete = matches!(op, ConceptOp::Delete);
            let planned = plan_with_session(root, index, path, kind, &op, open_paper.as_deref());
            match planned.and_then(|p| apply_with_session(&p, open_paper.as_deref_mut()).map(|()| p)) {
                Ok(p) => {
                    me.message = p.summary();
                    // Standing on a concept that has moved or gone would
                    // leave an empty star with no way back.
                    // ~~Both went to the top level.~~ CHANGED 2026-12-18
                    // (maintainer: "when i'm deleting the main node, i should
                    // go one level above, not to home"): a delete lands one
                    // level above the deleted concept.
                    if is_delete {
                        if let Some(target) = level_after_delete(me.current.as_ref(), path) {
                            me.set_current(target);
                        }
                    } else if me.current.as_ref().is_some_and(|c| c.path == path) {
                        me.set_current(None);
                    }
                    done = true;
                }
                Err(e) => me.message = format!("could not do that: {e}"),
            }
        };

        // ── Rename ──────────────────────────────────────────────────────
        if let Some((path, kind, name)) = self.rename_draft.clone() {
            let mut close = false;
            let mut submit = false;
            let mut text = name;
            egui::Window::new("Rename concept")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ui.ctx(), |ui| {
                    ui.label(format!("New name for {path}:"));
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut text)
                            .hint_text("name")
                            .desired_width(280.0),
                    );
                    if !field.has_focus() && text.is_empty() {
                        field.request_focus();
                    }
                    let entered =
                        field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.weak(
                        "Everything filed under it, and every artifact that names it, is updated.",
                    );
                    ui.horizontal(|ui| {
                        let named = !text.trim().is_empty();
                        if (ui.add_enabled(named, egui::Button::new("Rename")).clicked()
                            || (entered && named))
                            && named
                        {
                            submit = true;
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                });
            if submit {
                run(
                    self,
                    &path,
                    kind,
                    ConceptOp::Rename {
                        new_name: text.clone(),
                    },
                );
                self.rename_draft = None;
            } else if close {
                self.rename_draft = None;
            } else {
                self.rename_draft = Some((path, kind, text));
            }
        }

        // ── Move ────────────────────────────────────────────────────────
        if let Some((path, kind, query)) = self.move_draft.clone() {
            let mut close = false;
            let mut chosen: Option<String> = None;
            let mut text = query;
            egui::Window::new("Move concept")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ui.ctx(), |ui| {
                    ui.label(format!("New parent for {path}:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut text)
                            .hint_text("search concepts\u{2026}")
                            .desired_width(340.0),
                    );
                    if ui.button("\u{2191} the top level").clicked() {
                        chosen = Some(String::new());
                    }
                    ui.separator();
                    let entity_kind = kind;
                    for c in crate::collection_picker::rank(index, entity_kind, &text, &[]) {
                        // Its own subtree is not a destination; `plan`
                        // refuses it anyway, but offering it would invite
                        // the error rather than prevent it.
                        if c.path == path || c.path.starts_with(&format!("{path}/")) {
                            continue;
                        }
                        if ui.small_button(format!("\u{1F4C1} {}", c.path)).clicked() {
                            chosen = Some(c.path.clone());
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            if let Some(new_parent) = chosen {
                run(self, &path, kind, ConceptOp::Move { new_parent });
                self.move_draft = None;
            } else if close {
                self.move_draft = None;
            } else {
                self.move_draft = Some((path, kind, text));
            }
        }

        // ── A card dropped on another: confirm, then the same Move ──────
        if let Some(drop) = self.drop_draft.clone() {
            let op = ConceptOp::Move { new_parent: drop.new_parent.clone() };
            let preview = crate::concept_ops::plan(root, index, &drop.path, drop.kind, &op);
            match drop_dialog_ui(ui, &drop, preview.as_ref().map(|p| p.summary()).map_err(|e| e.to_string())) {
                Some(true) => {
                    run(self, &drop.path, drop.kind, op);
                    self.drop_draft = None;
                }
                Some(false) => self.drop_draft = None,
                None => {}
            }
        }

        // ── Delete, with the plan's own counts in the confirmation ──────
        if let Some((path, kind)) = self.delete_draft.clone() {
            let preview = crate::concept_ops::plan(root, index, &path, kind, &ConceptOp::Delete);
            let mut confirm = false;
            let mut close = false;
            egui::Window::new("Delete concept")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ui.ctx(), |ui| {
                    ui.label(format!("Delete {path}?"));
                    match &preview {
                        Ok(p) => {
                            ui.weak(p.summary());
                            ui.weak("Papers left with no classification go back to Unsorted.");
                        }
                        Err(e) => {
                            ui.colored_label(ui.visuals().warn_fg_color, e.to_string());
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(preview.is_ok(), egui::Button::new("Delete"))
                            .clicked()
                        {
                            confirm = true;
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                });
            if confirm {
                run(self, &path, kind, ConceptOp::Delete);
                self.delete_draft = None;
            } else if close {
                self.delete_draft = None;
            }
        }
        done
    }

    /// The "Add literature here" dialog: a fuzzy search over the library's
    /// papers, filing the chosen one under the armed concept.
    ///
    /// Returns `true` on the frame a paper is filed, so the caller can
    /// rebuild the shared index.
    ///
    /// Only the **user's own** papers are offered. Corpus literature is
    /// already filed by the corpus itself (`CorpusLiterature::topics`) and
    /// has no user-side `kovan.toml` to write a classification into — so
    /// offering it would be a control that cannot do anything.
    fn literature_dialog_ui(
        &mut self,
        ui: &mut egui::Ui,
        root: Option<&KovanRoot>,
        index: Option<&KnowledgeIndex>,
    ) -> bool {
        let (Some(root), Some(index)) = (root, index) else {
            return false;
        };
        let Some((concept, query)) = &mut self.literature_draft else {
            return false;
        };
        let concept = concept.clone();
        let mut chosen: Option<String> = None;
        let mut cancel = false;
        picker_window("Add literature", ui.ctx())
            .show(ui.ctx(), |ui| {
                ui.label(format!("File a paper under {concept}:"));
                ui.add(
                    egui::TextEdit::singleline(query)
                        .hint_text("search your library\u{2026}")
                        .desired_width(f32::INFINITY),
                );
                ui.separator();
                let hits = crate::autocomplete::library_candidates(
                    root,
                    index,
                    query,
                    &[crate::autocomplete::CandidateKind::Paper],
                );
                egui::ScrollArea::vertical()
                    .max_height(picker_list_height(ui, 32.0))
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        let mut any = false;
                        for hit in &hits {
                            // Corpus entries come back from the same search; they
                            // are not ours to reclassify.
                            if hit.node.starts_with("corpus:") {
                                continue;
                            }
                            any = true;
                            if ui
                                .button(format!(
                                    "{} \u{2014} {}",
                                    hit.candidate.label, hit.candidate.detail
                                ))
                                .clicked()
                            {
                                chosen = Some(hit.candidate.insert_text.clone());
                            }
                        }
                        if !any {
                            ui.weak("no matching paper in your library");
                        }
                    });
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });

        let mut filed = false;
        if let Some(citekey) = chosen {
            // A project path files under `projects`, a topic path under
            // `topics`; a corpus path is a topic, which is also the fallback
            // for a path the index does not know.
            let as_project = index
                .collections
                .iter()
                .find(|c| c.path == concept)
                .is_some_and(|c| c.kind == EntityKind::Project);
            match file_under(root, &citekey, &concept, as_project) {
                Ok(()) => {
                    self.message = format!("filed {citekey:?} under {concept:?}");
                    filed = true;
                }
                Err(e) => self.message = e,
            }
            self.literature_draft = None;
        }
        if cancel {
            self.literature_draft = None;
        }
        filed
    }

    /// Whether the map has been drilled into the synthetic **Recently
    /// opened** concept.
    fn showing_recent_inbox(&self) -> bool {
        self.current.as_ref().is_some_and(|id| {
            id.path == crate::runtime_graph::RECENT_PATH
                && id.namespace == crate::node_id::Namespace::Library
        })
    }

    /// The **Recently opened** inbox: one box per paper, most recent first.
    ///
    /// Shares [`Self::paper_inbox_ui`] with Unsorted rather than repeating
    /// it. The difference is only the source of the list and the wording:
    /// Unsorted's membership is the absence of a classification, this one's
    /// is local state that no one filed.
    ///
    /// Returns the citekey to open, if one was clicked.
    fn recent_inbox_ui(
        &self,
        ui: &mut egui::Ui,
        root: Option<&KovanRoot>,
        index: &KnowledgeIndex,
        recent: &crate::recent::RecentPapers,
    ) -> Option<String> {
        // Only papers the index still knows about. A citekey left over from
        // a paper since deleted or renamed would otherwise draw a box that
        // errors when clicked.
        let known: Vec<&PaperEntry> = recent
            .citekeys
            .iter()
            .filter_map(|k| index.papers.iter().find(|p| &p.citekey == k))
            .collect();
        self.paper_inbox_ui(
            ui,
            root,
            "Recently opened",
            "nothing opened yet in this library.",
            &format!("{} recently opened. Click one to open it.", known.len()),
            &known,
            false,
        )
    }

    /// Whether the map has been drilled into the synthetic **Unsorted**
    /// concept, so the inbox is what the user is asking to see.
    fn showing_unsorted_inbox(&self) -> bool {
        self.current.as_ref().is_some_and(|id| {
            id.path == crate::runtime_graph::UNSORTED_PATH
                && id.namespace == crate::node_id::Namespace::Library
        })
    }

    /// The Unsorted inbox: **one box per unclassified paper**, each with its
    /// own right-click menu (#273).
    ///
    /// Returns the citekey whose "Sort into…" was chosen, if any.
    ///
    /// # Why papers appear here as boxes at all
    ///
    /// Epic #241 is explicit that the map shows *"concepts and projects
    /// only"*, and #245 removed papers as rows on that basis. **Unsorted is
    /// the deliberate exception**, and the exception is narrow: papers are
    /// boxes *inside this view*, never nodes in the concept graph.
    ///
    /// The reason is structural rather than cosmetic. Everywhere else a
    /// paper is reached as a *citation of the concept it is filed under* —
    /// but an unsorted paper is by definition filed under nothing, so that
    /// mechanism cannot reach it. Sorting a paper requires seeing the paper.
    /// Drilling into Unsorted and finding an empty ring, which is what
    /// happened before this, made the inbox look empty when it was not.
    ///
    /// The view empties itself: a sorted paper leaves on the next rebuild,
    /// and `runtime_graph::needs_unsorted` drops the whole card once the
    /// last one is gone.
    fn unsorted_inbox_ui(
        &self,
        ui: &mut egui::Ui,
        root: Option<&KovanRoot>,
        index: &KnowledgeIndex,
    ) -> Option<String> {
        let papers = index.papers_in(crate::runtime_graph::UNSORTED_PATH);
        self.paper_inbox_ui(
            ui,
            root,
            "Unsorted",
            "nothing unsorted \u{2014} everything is filed.",
            &format!(
                "{} paper(s) with no classification. Right-click one to file it.",
                papers.len()
            ),
            &papers,
            true,
        )
    }

    /// One box per paper in a floating window — shared by the **Unsorted**
    /// and **Recently opened** inboxes.
    ///
    /// Both synthetic concepts are leaves that drill into a list of papers,
    /// and the only differences are the wording and what a click means, so
    /// they share the drawing rather than growing two copies that diverge.
    ///
    /// `sortable` picks the interaction: Unsorted offers "Sort into…" on a
    /// right-click and returns the citekey to file, while Recently opened
    /// returns the citekey to open on a plain click — filing a paper you
    /// merely read is not the gesture that view is for.
    #[allow(clippy::too_many_arguments)]
    fn paper_inbox_ui(
        &self,
        ui: &mut egui::Ui,
        root: Option<&KovanRoot>,
        title: &str,
        empty_hint: &str,
        header: &str,
        papers: &[&PaperEntry],
        sortable: bool,
    ) -> Option<String> {
        let mut chosen = None;
        egui::Window::new(title)
            .default_width(420.0)
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, 12.0))
            .show(ui.ctx(), |ui| {
                if papers.is_empty() {
                    ui.weak(empty_hint);
                    return;
                }
                ui.weak(header);
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(420.0)
                    .show(ui, |ui| {
                        for p in papers {
                            // Its own box, so each paper is a distinct
                            // right-click target rather than a row in a list.
                            egui::Frame::group(ui.style()).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let (title, author_year) = match root {
                                    Some(root) => bib_display(root, &p.citekey),
                                    None => (p.citekey.clone(), String::new()),
                                };
                                ui.strong(&title);
                                if !author_year.is_empty() {
                                    ui.weak(&author_year);
                                }
                                ui.weak(&p.citekey);
                                let resp = ui.interact(
                                    ui.min_rect(),
                                    ui.id().with(("inbox-box", &p.citekey)),
                                    egui::Sense::click(),
                                );
                                if sortable {
                                    resp.context_menu(|ui| {
                                        if ui.button("Sort into\u{2026}").clicked() {
                                            chosen = Some(p.citekey.clone());
                                            ui.close();
                                        }
                                    });
                                } else if resp.clicked() {
                                    chosen = Some(p.citekey.clone());
                                }
                            });
                            ui.add_space(4.0);
                        }
                    });
            });
        chosen
    }

    fn literature_card_ui(
        &self,
        ui: &mut egui::Ui,
        root: &KovanRoot,
        index: &KnowledgeIndex,
        graph: &KnowledgeGraph,
    ) {
        let Some(selected) = &self.selected else {
            return;
        };
        let Some(citekey) = selected.strip_prefix("paper:") else {
            return;
        };

        egui::Window::new("Literature card")
            .id(ui.id().with("literature-card"))
            .collapsible(false)
            .show(ui.ctx(), |ui| {
                let card = literature_card(root, index, graph, citekey);
                ui.strong(&card.title_or_citekey);
                if !card.author_year.is_empty() {
                    ui.label(&card.author_year);
                }
                if !card.topics.is_empty() || !card.projects.is_empty() {
                    ui.label(format!(
                        "Topics: {}  Projects: {}",
                        card.topics.join(", "),
                        card.projects.join(", ")
                    ));
                }
                ui.label(format!(
                    "{} notes, {} formulas, {} tables, {} graphs",
                    card.note_count, card.formula_count, card.table_count, card.graph_count
                ));
                ui.label(format!(
                    "{} citations, {} backlinks",
                    card.citation_count, card.backlink_count
                ));
                if !card.summary.is_empty() {
                    ui.separator();
                    ui.label(&card.summary);
                }
            });
    }
}

/// Where the map should stand after the concept at `deleted` is deleted,
/// when it was standing on it or inside it: one level above the deleted
/// concept (`Some(None)` is the top level). `None` when the current concept
/// is unaffected and the map stays where it is.
///
/// Walks up from the current concept with [`crate::runtime_graph::parent_of`],
/// the same step as the "up one level" card, until it leaves the deleted
/// subtree.
fn level_after_delete(
    current: Option<&crate::node_id::NodeId>,
    deleted: &str,
) -> Option<Option<crate::node_id::NodeId>> {
    let inside = |p: &str| p == deleted || p.starts_with(&format!("{deleted}/"));
    let mut at = current?.clone();
    if !inside(&at.path) {
        return None;
    }
    loop {
        match crate::runtime_graph::parent_of(&at) {
            Some(up) if inside(&up.path) => at = up,
            other => return Some(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::{Access, CiteKey};
    use crate::root::RootConfig;

    /// Maintainer, 2026-12-18: "when i'm deleting the main node, i should go
    /// one level above, not to home". Standing on the deleted concept, or
    /// inside it, lands one level above it; a level-1 concept lands on the
    /// top level; standing elsewhere does not move.
    #[test]
    fn deleting_the_concept_you_stand_on_goes_one_level_above_it() {
        use crate::node_id::{Namespace, NodeId};
        let at = |p: &str| NodeId::concept(Namespace::Library, p);
        // On it: its parent.
        assert_eq!(
            level_after_delete(Some(&at("my-topic/sub/leaf")), "my-topic/sub/leaf"),
            Some(Some(at("my-topic/sub")))
        );
        // Inside it: the deleted concept's parent, not the gone one.
        assert_eq!(
            level_after_delete(Some(&at("my-topic/sub/leaf")), "my-topic/sub"),
            Some(Some(at("my-topic")))
        );
        // A level-1 concept: the top level.
        assert_eq!(level_after_delete(Some(&at("my-topic")), "my-topic"), Some(None));
        // Elsewhere, or a sibling sharing a prefix: stay.
        assert_eq!(level_after_delete(Some(&at("other/sub")), "my-topic"), None);
        assert_eq!(level_after_delete(Some(&at("my-topic-2")), "my-topic"), None);
        assert_eq!(level_after_delete(None, "my-topic"), None);
    }

    fn make_root() -> (tempfile::TempDir, KovanRoot) {
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        (dir, root)
    }

    /// The standard corpus's root lays its 19 IAEA issues out as the IAEA
    /// Milestones icon chart does (maintainer direction, 2026-10-14): three
    /// rows beneath the centre, six, seven and six, each read left to right.
    /// The titles are the chart's labels in the chart's reading order, except
    /// that the chart (2024) says "Stakeholder engagement" where the concept
    /// tree, after NG-G-3.1 Rev. 1, says "Stakeholder involvement"; the tree's
    /// title is kept. Every other star keeps the ring.
    #[test]
    #[cfg(all(feature = "gui", not(target_os = "android")))]
    fn the_corpus_root_follows_the_iaea_chart_rows() {
        use crate::node_id::{Namespace, NodeId};
        let chart: [[&str; 7]; 3] = [
            [
                "National position",
                "Nuclear safety",
                "Management",
                "Funding and financing",
                "Legal framework",
                "Safeguards",
                "",
            ],
            [
                "Regulatory framework",
                "Radiation protection",
                "Electrical grid",
                "Human resource development",
                "Stakeholder involvement",
                "Site and supporting facilities",
                "Environmental protection",
            ],
            [
                "Emergency planning",
                "Nuclear security",
                "Nuclear fuel cycle",
                "Radioactive waste management",
                "Industrial involvement",
                "Procurement",
                "",
            ],
        ];
        let root = NodeId::concept(Namespace::Corpus, crate::corpus::ROOT_TOPIC);
        let ring = crate::runtime_graph::children(None, Some(&root));
        assert_eq!(ring.len(), 19);
        let layout = auto_layout(Some(&root), &[0; 19], true);
        assert_eq!(layout.ring.len(), 19);
        let mut k = 0;
        let mut row_y = Vec::new();
        for (r, labels) in chart.iter().enumerate() {
            let labels: Vec<&str> = labels.iter().copied().filter(|l| !l.is_empty()).collect();
            let row = &layout.ring[k..k + labels.len()];
            for (j, label) in labels.iter().enumerate() {
                // The map shows "N. Title"; the chart has no numbers.
                let (_, title) = ring[k + j].title.split_once(". ").expect("numbered");
                assert_eq!(title, *label, "row {r}, column {j}");
                assert_eq!(row[j].y, row[0].y, "{label} is level with its row");
                if j > 0 {
                    assert!(row[j].x > row[j - 1].x, "{label} is right of its neighbour");
                }
            }
            row_y.push(row[0].y);
            k += labels.len();
        }
        assert!(0.0 < row_y[0] && row_y[0] < row_y[1] && row_y[1] < row_y[2]);

        // Anywhere else, the ring as before.
        let other = NodeId::concept(Namespace::Corpus, "02-nuclear-safety");
        assert_eq!(
            auto_layout(Some(&other), &[0; 5], true),
            crate::mindmap_view::star_layout_with_parent(&[0; 5], true)
        );
        assert_eq!(
            auto_layout(None, &[0; 3], false),
            crate::mindmap_view::star_layout(&[0; 3])
        );
    }

    /// #285: a hyperlink the user made shows as a removable link card, on
    /// both ends of the link, and points at the other concept.
    #[test]
    #[cfg(all(feature = "gui", not(target_os = "android")))]
    fn a_concept_hyperlink_shows_as_a_link_card_from_both_ends() {
        use crate::node_id::{Namespace, NodeId};
        let (_dir, root) = make_root();
        EntityConfig::topic("njoy", "NJOY")
            .save(&root.topics_dir().join("njoy"))
            .unwrap();
        let index = crate::index::KnowledgeIndex::rebuild(&root);
        let mine = NodeId::concept(Namespace::Library, "njoy");
        let corpus = NodeId::concept(Namespace::Corpus, crate::corpus::ROOT_TOPIC);
        crate::connections::add(&root, &mine, &corpus).unwrap();

        let mut cache = LinkCache::default();
        let here = cache.hyperlinks(&root, Some(&index), &mine);
        assert_eq!(here.len(), 1);
        assert!(matches!(&here[0].target, LinkTarget::Concept(id) if *id == corpus));

        // Persisted once, seen from both ends.
        let there = cache.hyperlinks(&root, Some(&index), &corpus);
        assert_eq!(there.len(), 1);
        assert!(matches!(&there[0].target, LinkTarget::Concept(id) if *id == mine));

        // And a concept with no links has none.
        assert!(cache
            .hyperlinks(
                &root,
                Some(&index),
                &NodeId::concept(Namespace::Library, "elsewhere")
            )
            .is_empty());
    }

    /// #286, as corrected on 2026-09-23: an artifact connected to a topic in
    /// the PDF reader is offered on that concept's **right-click menu**, and
    /// is *not* drawn as a card — "differentiate between artifacts and
    /// hyperlinks. artifacts should live in the right click when i right
    /// click a box, hyperlinks can live as linked boxes".
    ///
    /// The relation names the topic by its **library** path, which is what
    /// the reader writes; the star is standing on the node the map shows.
    /// Both go through `canonical_concept`, so a mirrored library path and
    /// the corpus node it stands for are the same place — without that the
    /// card silently fails to appear.
    #[test]
    #[cfg(all(feature = "gui", not(target_os = "android")))]
    fn a_relation_from_a_paper_is_offered_on_the_menu_not_drawn_as_a_card() {
        use crate::node_id::{Namespace, NodeId};
        let (_dir, root) = make_root();
        EntityConfig::topic("htgrs", "HTGRs")
            .save(&root.topics_dir().join("htgrs"))
            .unwrap();
        EntityConfig::paper(
            CiteKey::parse("wang2018multiphysics").unwrap(),
            Access::Open,
        )
        .with_topics(["htgrs"])
        .save_paper(&root.paper_dir("wang2018multiphysics"))
        .unwrap();
        let mut paper = crate::session::PaperSession::open(&root, "wang2018multiphysics").unwrap();
        paper.append_block(
            "# Conduction Coefficient\n\n```toml\n[kovan]\nid = \"conduction-coeff\"\nkind = \"note\"\ncreated = \"c\"\nmodified = \"m\"\n```\n",
        );
        paper.save_document().unwrap();
        let index = crate::index::KnowledgeIndex::rebuild(&root);

        crate::relation::add_connection(
            &root,
            &crate::graph::artifact_node("wang2018multiphysics", "conduction-coeff"),
            &crate::graph::collection_node("htgrs"),
            crate::relation::RelationKind::RelatedTo,
        )
        .unwrap();

        let mut cache = LinkCache::default();
        let here = NodeId::concept(Namespace::Library, "htgrs");
        let linked = cache.linked_artifacts(&root, Some(&index), &here);
        assert_eq!(
            linked.len(),
            1,
            "the linked artifact is missing: {linked:?}"
        );
        assert!(
            linked[0].label.contains("conduction-coeff"),
            "{}",
            linked[0].label
        );
        assert_eq!(linked[0].citekey, "wang2018multiphysics");
        // 2026-12-14: the artifact id is kept, and opening the entry asks for
        // the artifact, not just its paper (kovan AGENTS.md).
        assert_eq!(linked[0].artifact.as_deref(), Some("conduction-coeff"));
        match linked_artifact_action(&linked[0]) {
            MindmapAction::OpenArtifact { citekey, artifact } => {
                assert_eq!((citekey.as_str(), artifact.as_str()), ("wang2018multiphysics", "conduction-coeff"))
            }
            _ => panic!("a linked artifact must open the artifact, not only its paper"),
        }
        assert!(
            cache.hyperlinks(&root, Some(&index), &here).is_empty(),
            "a relation must not also be drawn as a hyperlink card"
        );
    }

    /// The mirror case the canonicalisation is actually for: the reader
    /// records the connection against the **library** path of a topic that
    /// mirrors a corpus one, while the map has you standing on the **corpus**
    /// node. They are the same place, and the card has to appear there.
    ///
    /// Both directions are asserted because each is carried by a *different*
    /// half of the canonicalisation, which a first version of this test got
    /// wrong: canonicalising the **relation's end** is what makes the card
    /// appear on the corpus node, and canonicalising **`current`** is what
    /// makes it appear when you are standing on the library mirror instead.
    /// Each half was checked capable of failing by removing it. The failure
    /// is silent on screen either way — the card simply is not drawn.
    #[test]
    #[cfg(all(feature = "gui", not(target_os = "android")))]
    fn a_relation_to_a_mirrored_library_topic_shows_on_its_corpus_node() {
        use crate::node_id::{Namespace, NodeId};
        let (_dir, root) = make_root();
        // A corpus topic path, mirrored into the user's library — the shape
        // `runtime_graph::is_corpus_mirror` is about.
        let mirrored = crate::corpus::topics()[1].path;
        assert!(crate::runtime_graph::is_corpus_mirror(mirrored));
        let mut dir = root.topics_dir();
        for segment in mirrored.split('/') {
            dir = dir.join(segment);
            EntityConfig::topic(segment, segment).save(&dir).unwrap();
        }
        EntityConfig::paper(CiteKey::parse("lee2020corrosion").unwrap(), Access::Open)
            .save_paper(&root.paper_dir("lee2020corrosion"))
            .unwrap();
        let mut paper = crate::session::PaperSession::open(&root, "lee2020corrosion").unwrap();
        paper.append_block(
            "# A Note\n\n```toml\n[kovan]\nid = \"a-note\"\nkind = \"note\"\ncreated = \"c\"\nmodified = \"m\"\n```\n",
        );
        paper.save_document().unwrap();
        let index = crate::index::KnowledgeIndex::rebuild(&root);

        crate::relation::add_connection(
            &root,
            &crate::graph::artifact_node("lee2020corrosion", "a-note"),
            &crate::graph::collection_node(mirrored),
            crate::relation::RelationKind::RelatedTo,
        )
        .unwrap();

        let mut cache = LinkCache::default();
        let on_corpus_node = cache.linked_artifacts(
            &root,
            Some(&index),
            &NodeId::concept(Namespace::Corpus, mirrored),
        );
        assert_eq!(
            on_corpus_node.len(),
            1,
            "the link made against the library mirror is invisible on the corpus node"
        );
        assert!(on_corpus_node[0].label.contains("a-note"));

        // And the other way round: standing on the library mirror itself.
        let on_library_mirror = cache.linked_artifacts(
            &root,
            Some(&index),
            &NodeId::concept(Namespace::Library, mirrored),
        );
        assert_eq!(
            on_library_mirror.len(),
            1,
            "the same link is invisible from the mirror node it was made against"
        );
    }

    /// A hyperlink card to an artifact follows to the artifact; one to a
    /// whole paper opens the paper; a concept travels (no action). Before
    /// 2026-12-14 the artifact id was dropped here (kovan AGENTS.md).
    #[test]
    #[cfg(all(feature = "gui", not(target_os = "android")))]
    fn following_a_link_to_an_artifact_asks_for_the_artifact() {
        use crate::node_id::{Namespace, NodeId};
        let artifact_node = candidate_node_id(&crate::graph::artifact_node("wang2018multiphysics", "conduction-coeff"))
            .expect("an artifact node id");
        match follow_action(&link_target(&artifact_node)) {
            Some(MindmapAction::OpenArtifact { citekey, artifact }) => {
                assert_eq!((citekey.as_str(), artifact.as_str()), ("wang2018multiphysics", "conduction-coeff"))
            }
            _ => panic!("a card linking an artifact must open the artifact"),
        }
        let paper_node = candidate_node_id(&crate::graph::paper_node("wang2018multiphysics")).expect("a paper node id");
        match follow_action(&link_target(&paper_node)) {
            Some(MindmapAction::OpenPaper(citekey)) => assert_eq!(citekey, "wang2018multiphysics"),
            _ => panic!("a card linking a paper opens the paper"),
        }
        assert!(follow_action(&link_target(&NodeId::concept(Namespace::Library, "htgrs"))).is_none());
    }

    /// The finder hands back two identity syntaxes; both have to be readable
    /// or "Add hyperlink…" silently skips half its own candidates (#285).
    #[test]
    #[cfg(all(feature = "gui", not(target_os = "android")))]
    fn a_candidates_node_id_is_read_in_either_syntax() {
        use crate::node_id::{Namespace, NodeId};
        assert_eq!(
            candidate_node_id("collection:htgrs/fuel"),
            Some(NodeId::concept(Namespace::Library, "htgrs/fuel"))
        );
        assert_eq!(
            candidate_node_id("corpus:concept/nuclear-data"),
            Some(NodeId::concept(Namespace::Corpus, "nuclear-data"))
        );
        assert_eq!(candidate_node_id("nonsense"), None);
    }

    #[test]
    #[cfg(all(feature = "gui", not(target_os = "android")))]
    fn star_cards_show_concepts_with_papers_as_citations() {
        use crate::node_id::{Namespace, NodeId};
        let (_dir, root) = make_root();
        EntityConfig::topic("htgrs", "HTGRs")
            .save(&root.topics_dir().join("htgrs"))
            .unwrap();
        EntityConfig::topic("fuel", "Fuel")
            .save(&root.topics_dir().join("htgrs").join("fuel"))
            .unwrap();
        EntityConfig::paper(
            CiteKey::parse("wang2018multiphysics").unwrap(),
            Access::Open,
        )
        .with_topics(["htgrs"])
        .save_paper(&root.paper_dir("wang2018multiphysics"))
        .unwrap();
        let index = KnowledgeIndex::rebuild(&root);
        let entries = std::collections::HashMap::new();

        // The top: the corpus root beside the user's topic, no centre card,
        // no paper cards; the user topic's badge counts its paper and its
        // sub-concept.
        let (centre, ring) = MindmapState::star_cards(Some(&index), &entries, None);
        assert!(centre.is_none());
        let titles: Vec<&str> = ring.iter().map(|c| c.concept.title.as_str()).collect();
        // The synthetic "Recently opened" inbox sits on the ring beside the
        // user's concepts once the library has papers (2026-09-24). It
        // carries no citations of its own: its membership is local state,
        // not a classification, so nothing is filed under it.
        assert_eq!(
            titles,
            [crate::corpus::ROOT_TITLE, "HTGRs", "Recently opened"]
        );
        assert!(
            ring.last().is_some_and(|c| c.citations.is_empty()),
            "the recents inbox is not a topic papers are filed under"
        );
        assert_eq!(ring[1].citations.len(), 1);
        assert_eq!(ring[1].concept.sub_concepts, 1);

        // On "htgrs": the concept at the centre carrying the paper as a
        // citation, and only its sub-concept on the ring.
        let htgrs = NodeId::concept(Namespace::Library, "htgrs");
        let (centre, ring) = MindmapState::star_cards(Some(&index), &entries, Some(&htgrs));
        let centre = centre.expect("a centre card");
        assert_eq!(centre.citations[0].citekey, "wang2018multiphysics");
        assert_eq!(ring.len(), 1);
        assert_eq!(
            ring[0].concept.id,
            NodeId::concept(Namespace::Library, "htgrs/fuel")
        );
    }

    /// ~~`delete_concept_removes_an_empty_one_and_refuses_a_populated_one`~~
    /// and ~~`renaming_a_concept_keeps_its_path`~~ **REMOVED 2026-09-23.**
    /// They pinned the deliberately limited CRUD this module used to
    /// implement itself — a rename that changed only the display name, and a
    /// delete that refused a populated concept. Both limits are gone now
    /// that `crate::concept_ops` does the transactional rewrite, and that
    /// module's own tests cover rename, move and delete against a library
    /// with papers and artifacts referring to the paths involved.
    /// A subtopic added under a **corpus** topic appears as a light-green
    /// user concept under it, and does not also appear as a second top-level
    /// branch (#274; maintainer 2026-09-22: "i should see a light green node
    /// popping out and linked").
    ///
    /// Three things have to hold together for that, and each failed on its
    /// own at some point: the ancestor path must be materialised as entities
    /// or `scan_collections` never reaches the new node; `children` must ask
    /// the index as well as the corpus; and `top_level` must not list the
    /// mirrored ancestors as concepts of their own.
    #[test]
    #[cfg(all(feature = "gui", not(target_os = "android")))]
    fn a_subtopic_under_a_corpus_topic_shows_beneath_it() {
        use crate::node_id::{Namespace, NodeId};
        use crate::runtime_graph::{children, top_level, ConceptKind};

        let (_dir, root) = make_root();
        let parent = "02-nuclear-safety/fuel-system-design/triso-coated-particle-fuel";
        assert!(
            crate::corpus::topic_at(parent).is_some(),
            "fixture assumes this corpus topic exists"
        );

        let index = KnowledgeIndex::rebuild(&root);
        create_subtopic(&root, &index, parent, "My TRISO Notes", EntityKind::Topic).unwrap();
        let index = KnowledgeIndex::rebuild(&root);

        let under = children(
            Some(&index),
            Some(&NodeId::concept(Namespace::Corpus, parent)),
        );
        let mine = under
            .iter()
            .find(|c| c.title == "My TRISO Notes")
            .expect("the new subtopic is drawn under its corpus parent");
        assert_eq!(
            mine.kind,
            ConceptKind::Topic,
            "a user topic (light green), not a corpus one"
        );
        assert_eq!(mine.id.namespace, Namespace::Library);

        // The mirrored ancestors exist on disk so the tree is walkable, but
        // they are scaffolding — the corpus node already represents them, at
        // *every* level. The maintainer saw both halves of this fail:
        // "there is a TRISO (corpus) and triso (topic)" and "Fuel & Materials
        // now has a fuel-and-materials".
        let tops: Vec<String> = top_level(Some(&index))
            .into_iter()
            .map(|c| c.title)
            .collect();
        assert!(
            !tops.iter().any(|t| t == "02-nuclear-safety"),
            "the mirrored corpus path must not become its own branch: {tops:?}"
        );

        for (parent, twin) in [
            ("02-nuclear-safety", "fuel-system-design"),
            (
                "02-nuclear-safety/fuel-system-design",
                "triso-coated-particle-fuel",
            ),
        ] {
            let kids: Vec<String> = children(
                Some(&index),
                Some(&NodeId::concept(Namespace::Corpus, parent)),
            )
            .into_iter()
            .map(|c| c.title)
            .collect();
            assert!(
                !kids.iter().any(|t| t == twin),
                "{parent} shows a slugified twin {twin:?} beside its corpus card: {kids:?}"
            );
        }
    }

    /// Papers not yet classified are never lost: at the top they are the
    /// citations of a synthetic "Unsorted" card.
    #[test]
    #[cfg(all(feature = "gui", not(target_os = "android")))]
    fn unsorted_papers_appear_under_a_synthetic_card() {
        let (_dir, root) = make_root();
        EntityConfig::paper(CiteKey::parse("orphan2020paper").unwrap(), Access::Open)
            .with_topics(["unsorted"])
            .save_paper(&root.paper_dir("orphan2020paper"))
            .unwrap();
        let index = KnowledgeIndex::rebuild(&root);
        let (_, ring) =
            MindmapState::star_cards(Some(&index), &std::collections::HashMap::new(), None);
        let unsorted = ring
            .iter()
            .find(|c| c.concept.kind == crate::runtime_graph::ConceptKind::Unsorted)
            .expect("an Unsorted card");
        assert_eq!(unsorted.citations[0].citekey, "orphan2020paper");
    }

    /// Drag and drop (maintainer, 2026-12-17): a concept may be dropped on
    /// one of the same kind to move under it, never on itself, its own
    /// sub-concept or where it already is; the target is the allowed card
    /// under the pointer.
    #[test]
    fn a_concept_drops_only_where_it_can_move() {
        use EntityKind::{Project, Topic};
        assert!(drop_allowed("loops/a", Topic, "loops/b", Topic));
        assert!(drop_allowed("loops/a", Topic, "other", Topic));
        assert!(!drop_allowed("loops/a", Topic, "loops", Topic), "already there");
        assert!(!drop_allowed("loops", Topic, "loops", Topic), "itself");
        assert!(!drop_allowed("loops", Topic, "loops/a", Topic), "its own sub-concept");
        assert!(!drop_allowed("loops/a", Topic, "plan", Project), "another kind");
        assert!(drop_allowed("a", Topic, "b", Topic));
        let card = |x: f32| egui::Rect::from_min_size(egui::pos2(x, 0.0), egui::vec2(100.0, 40.0));
        let targets = vec![
            (card(0.0), "loops/a".to_string(), Topic, "A".to_string()),
            (card(200.0), "loops/b".to_string(), Topic, "B".to_string()),
        ];
        assert_eq!(drop_target(&targets, egui::pos2(250.0, 20.0), "loops/a", Topic).map(|t| t.1.as_str()), Some("loops/b"));
        assert_eq!(drop_target(&targets, egui::pos2(50.0, 20.0), "loops/a", Topic), None, "not on itself");
        assert_eq!(drop_target(&targets, egui::pos2(150.0, 20.0), "loops/a", Topic), None, "not between cards");
    }

    /// Maintainer, 2026-12-28: right-click a node, "Add website/BibTeX here…", and
    /// the map asks for Ingest Website filing under that node. By pointer
    /// events. `KOVAN_SHOT_DIR` takes a picture of the menu.
    #[test]
    fn a_node_menu_offers_add_website() {
        let (_dir, root) = make_root();
        for (path, title) in [("loops", "Loops"), ("loops/a", "Alpha")] {
            EntityConfig::topic(path.rsplit('/').next().unwrap(), title).save(&root.topics_dir().join(path)).unwrap();
        }
        let index = KnowledgeIndex::rebuild(&root);
        let graph = KnowledgeGraph::rebuild(&root, &index);
        let mut state = MindmapState::default();
        state.set_current(Some(crate::node_id::NodeId::concept(crate::node_id::Namespace::Library, "loops")));
        let ctx = egui::Context::default();
        bugis::style::install_fonts(&ctx);
        bugis::Theme::GruvboxDark.apply(&ctx);
        let size = egui::vec2(1400.0, 900.0);
        let mut shots = crate::app::headless_shot::Shooter::default();
        let mut frame = |events: Vec<egui::Event>, shot: bool| {
            let mut action = None;
            let out = shots.frame_with_events(&ctx, size, events, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    action = state.ui(ui, Some(&root), Some(&index), Some(&graph), None, None);
                });
            });
            let texts: Vec<(String, egui::Pos2)> = out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((t.galley.job.text.clone(), t.galley.rect.translate(t.pos.to_vec2()).center())),
                    _ => None,
                })
                .collect();
            if let (Ok(d), true) = (std::env::var("KOVAN_SHOT_DIR"), shot) {
                let bg = ctx.global_style().visuals.panel_fill;
                shots.save(&ctx, out, size, bg, &std::path::Path::new(&d).join("mindmap-add-website.png"));
            }
            (action, texts)
        };
        let press = |at: egui::Pos2, button, pressed| {
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton { pos: at, button, pressed, modifiers: Default::default() },
            ]
        };
        for _ in 0..3 {
            frame(vec![], false);
        }
        let find = |texts: &[(String, egui::Pos2)], label: &str| {
            texts.iter().rev().find(|(t, _)| t == label).map(|(_, p)| *p).unwrap_or_else(|| panic!("{label}: {texts:?}"))
        };
        let card = find(&frame(vec![], false).1, "Alpha");
        frame(press(card, egui::PointerButton::Secondary, true), false);
        frame(press(card, egui::PointerButton::Secondary, false), false);
        frame(vec![], false);
        let entry = find(&frame(vec![], true).1, "Add website/BibTeX here\u{2026}");
        frame(press(entry, egui::PointerButton::Primary, true), false);
        let (action, _) = frame(press(entry, egui::PointerButton::Primary, false), false);
        assert!(matches!(action, Some(MindmapAction::IngestWebsite { concept, project: false }) if concept == "loops/a"));
    }

    /// Maintainer, 2026-12-21: right-click a concept, "Add equation
    /// here…", and the equation editor (the one Craft Report uses) opens in
    /// place of the map; Save and go back writes `equations/<slug>/`
    /// (kovan.toml filed under that concept, kovan.md, the .tex) and
    /// returns to the map, whose menu then lists the equation and opens it
    /// again. Headless, by pointer events.
    #[test]
    fn add_equation_here_opens_the_editor_and_saves_a_folder() {
        assert_eq!(equation_classification(EntityKind::Project, "p").projects, ["p"]);
        assert!(equation_classification(EntityKind::Topic, "").is_empty(), "the top of the library: unfiled");
        let (_dir, root) = make_root();
        for (path, title) in [("loops", "Loops"), ("loops/a", "Alpha")] {
            EntityConfig::topic(path.rsplit('/').next().unwrap(), title).save(&root.topics_dir().join(path)).unwrap();
        }
        let index = KnowledgeIndex::rebuild(&root);
        let graph = KnowledgeGraph::rebuild(&root, &index);
        let mut state = MindmapState::default();
        state.set_current(Some(crate::node_id::NodeId::concept(crate::node_id::Namespace::Library, "loops")));
        let ctx = egui::Context::default();
        bugis::style::install_fonts(&ctx);
        bugis::Theme::GruvboxDark.apply(&ctx);
        let bg = ctx.global_style().visuals.panel_fill;
        let out_dir = std::env::var_os("KOVAN_SHOT_DIR").map(std::path::PathBuf::from);
        let size = egui::vec2(1400.0, 900.0);
        let mut shots = crate::app::headless_shot::Shooter::default();
        let mut frame = |state: &mut MindmapState, events: Vec<egui::Event>, shot: Option<&str>| -> Vec<(String, egui::Rect)> {
            let out = shots.frame_with_events(&ctx, size, events, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = state.ui(ui, Some(&root), Some(&index), Some(&graph), None, None);
                });
            });
            let texts = out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((t.galley.job.text.clone(), t.galley.rect.translate(t.pos.to_vec2()))),
                    _ => None,
                })
                .collect();
            if let (Some(d), Some(name)) = (&out_dir, shot) {
                shots.save(&ctx, out, size, bg, &d.join(name));
            }
            texts
        };
        fn press(at: egui::Pos2, button: egui::PointerButton, pressed: bool) -> Vec<egui::Event> {
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton { pos: at, button, pressed, modifiers: Default::default() },
            ]
        }
        // Click the text `label` (after a right-click on `card` when given).
        fn click<F: FnMut(&mut MindmapState, Vec<egui::Event>, Option<&str>) -> Vec<(String, egui::Rect)>>(
            frame: &mut F,
            state: &mut MindmapState,
            card: Option<&str>,
            label: &str,
        ) {
            let mut shown = frame(state, vec![], None);
            if let Some(card) = card {
                // The last match: the card, drawn after the breadcrumb.
                let at = shown.iter().rev().find(|(t, _)| t == card).map(|(_, r)| r.center()).unwrap_or_else(|| panic!("card {card}: {shown:?}"));
                frame(state, press(at, egui::PointerButton::Secondary, true), None);
                frame(state, press(at, egui::PointerButton::Secondary, false), None);
                shown = frame(state, vec![], None);
            }
            let at = shown.iter().find(|(t, _)| t == label).map(|(_, r)| r.center()).unwrap_or_else(|| panic!("{label}: {shown:?}"));
            frame(state, press(at, egui::PointerButton::Primary, true), None);
            frame(state, press(at, egui::PointerButton::Primary, false), None);
        }
        for _ in 0..3 {
            frame(&mut state, vec![], None);
        }
        click(&mut frame, &mut state, Some("Alpha"), "Add equation here\u{2026}");
        let open = state.equation.as_ref().expect("the editor opens");
        assert_eq!(open.classification.topics, ["loops/a"]);
        let body = "Fourier:\n\n$$q = -k \\nabla T$$";
        state.equation.as_mut().expect("open").editor.kvim.load_text(body);
        state.equation.as_mut().expect("open").editor.name = "Fourier's law".into();
        for _ in 0..400 {
            frame(&mut state, vec![], None);
            if !state.equation.as_ref().expect("open").editor.busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        frame(&mut state, vec![], None);
        let shown = frame(&mut state, vec![], Some("mindmap-equation-editor.png"));
        assert_eq!(state.equation.as_ref().expect("open").editor.preview.drawn(), (2, Vec::new()), "both paragraphs typeset");
        assert!(shown.iter().any(|(t, _)| t == "Preview") && shown.iter().any(|(t, _)| t.contains("Typst and MiTeX")), "the shared editor: {shown:?}");
        click(&mut frame, &mut state, None, "Save and go back");
        assert!(state.equation.is_none(), "back to the map");
        let folder = crate::equation::equations_dir(&root).join("fourier-s-law");
        for f in ["kovan.toml", "kovan.md", "fourier-s-law.tex"] {
            assert!(folder.join(f).is_file(), "{f}");
        }
        assert_eq!(crate::equation::read_body(&root, "fourier-s-law").expect("body"), body);
        assert!(std::fs::read_to_string(folder.join("kovan.toml")).expect("toml").contains("loops/a"));
        // The concept's menu lists it, and opens it again.
        click(&mut frame, &mut state, Some("Alpha"), "\u{2211} Fourier's law");
        let open = state.equation.as_ref().expect("it opens");
        assert_eq!((open.editor.id.as_deref(), open.editor.text()), (Some("fourier-s-law"), body.to_string()));
        state.equation = None;

        // Equations are cards (maintainer, 2026-12-21: "finish the three
        // things"): one added on the centre concept is drawn in its star,
        // and a double-click on the card opens it.
        click(&mut frame, &mut state, Some("Loops"), "Add equation here\u{2026}");
        assert_eq!(state.equation.as_ref().expect("editor").classification.topics, ["loops"]);
        state.equation.as_mut().expect("open").editor.kvim.load_text("$$Q = UA\\,\\Delta T$$");
        state.equation.as_mut().expect("open").editor.name = "Heat balance".into();
        click(&mut frame, &mut state, None, "Save and go back");
        // The view re-fits to the new card over a few frames; and egui
        // counts a click within 0.6 s of simulated time (1/60 s a frame) of
        // the Save click as part of a triple click, so wait past that.
        for _ in 0..45 {
            frame(&mut state, vec![], None);
        }
        let shown = frame(&mut state, vec![], Some("mindmap-equation-card.png"));
        let at = shown.iter().find(|(t, _)| t == "\u{2211} Heat balance").map(|(_, r)| r.center()).unwrap_or_else(|| panic!("the card: {shown:?}"));
        assert!(!shown.iter().any(|(t, _)| t == "\u{2211} Fourier's law"), "Alpha's equation is on Alpha's menu, not in this star");
        for pressed in [true, false, true, false] {
            frame(&mut state, press(at, egui::PointerButton::Primary, pressed), None);
        }
        assert_eq!(state.equation.as_ref().and_then(|o| o.editor.id.as_deref()), Some("heat-balance"), "double-click opens it");
        state.equation = None;
        click(&mut frame, &mut state, Some("\u{2211} Heat balance"), "Edit equation");
        assert_eq!(state.equation.as_ref().and_then(|o| o.editor.id.as_deref()), Some("heat-balance"), "so does the card's menu");
        state.equation = None;

        // A hyperlink from the concept to an equation is a link card with
        // the equation's title; following it opens the equation.
        crate::connections::add(
            &root,
            &crate::node_id::NodeId::concept(crate::node_id::Namespace::Library, "loops"),
            &crate::node_id::NodeId::equation("fourier-s-law"),
        )
        .expect("link");
        assert!(matches!(
            follow_action(&link_target(&crate::node_id::NodeId::equation("fourier-s-law"))),
            Some(MindmapAction::OpenEquation(s)) if s == "fourier-s-law"
        ));
        let shown = frame(&mut state, vec![], None);
        let shown = if shown.iter().any(|(t, _)| t == "\u{2211} Fourier's law") { shown } else { frame(&mut state, vec![], None) };
        assert!(shown.iter().any(|(t, _)| t == "\u{2211} Fourier's law"), "the link card names the equation: {shown:?}");
        let (eq_cards_here, _) = (equation_cards_for(&crate::equation::list(&root), None, None), ());
        assert!(eq_cards_here.is_empty(), "both equations are filed, so the top shows none");

        // Delete (maintainer, 2026-12-21: "delete button for equation ...
        // delete the entire equation folder"): from the card's menu, after
        // a confirmation that Cancel leaves everything as it was.
        let heat = crate::equation::equations_dir(&root).join("heat-balance");
        click(&mut frame, &mut state, Some("\u{2211} Heat balance"), "Delete equation\u{2026}");
        // A new window's first frame only measures it; then it fades in.
        for _ in 0..20 {
            frame(&mut state, vec![], None);
        }
        let shown = frame(&mut state, vec![], Some("mindmap-equation-delete-confirm.png"));
        assert!(shown.iter().any(|(t, _)| t.contains("equations/heat-balance/") && t.contains("cannot be undone")), "the confirmation says what goes: {shown:?}");
        click(&mut frame, &mut state, None, "Cancel");
        assert!(heat.join("kovan.toml").is_file(), "Cancel deletes nothing");
        click(&mut frame, &mut state, Some("\u{2211} Heat balance"), "Delete equation\u{2026}");
        click(&mut frame, &mut state, None, "Delete");
        assert!(!heat.exists(), "the whole folder is gone");
        let shown = frame(&mut state, vec![], None);
        assert!(!shown.iter().any(|(t, _)| t == "\u{2211} Heat balance"), "and its card");

        // Cancel leaves the editor without saving (2026-12-21).
        state.open_equation(&root, "fourier-s-law");
        click(&mut frame, &mut state, None, "Cancel");
        assert!(state.equation.is_none(), "nothing unsaved: Cancel leaves at once");

        // And from the editor's Delete equation button; its hyperlink goes
        // with it, and the editor closes.
        state.open_equation(&root, "fourier-s-law");
        click(&mut frame, &mut state, None, "Delete equation");
        frame(&mut state, vec![], None);
        let shown = frame(&mut state, vec![], None);
        assert!(shown.iter().any(|(t, _)| t.contains("1 connection(s)")), "the hyperlink is counted: {shown:?}");
        click(&mut frame, &mut state, None, "Delete");
        assert!(state.equation.is_none(), "the editor closes");
        assert!(crate::equation::list(&root).is_empty());
        assert!(crate::connections::load(&root).is_empty(), "the hyperlink to it went too");
    }

    /// gh:#2178, headless with real clicks: "Add hyperlink…" offers code
    /// items; linked ones are cards; double-click asks for Code Review at
    /// that function; a deleted one is marked missing and follows nowhere.
    #[test]
    fn a_linked_function_is_drawn_and_opens_in_code_review() {
        use crate::node_id::{Namespace, NodeId};
        // A folder that mounts a code repository, read as the app reads it.
        let mut config = crate::root::RootConfig::new("t", "T");
        config.repos.code.push(crate::corpus_tiers::CorpusRepoConfig {
            name: "demo".to_string(),
            path: "code/demo".into(),
            remote: None,
            branch: None,
            default: false,
            writable: false,
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(dir.path(), config, false).expect("root");
        EntityConfig::topic("loops", "Loops").save(&root.topics_dir().join("loops")).unwrap();
        crate::mindmap_code::tests::repo(&dir.path().join("code/demo"));
        let here = NodeId::concept(Namespace::Library, "loops");
        for code in ["library:code/kinetics/decay", "library:code/Mesh.cells", "library:code/kinetics/gone"] {
            crate::connections::add(&root, &here, &NodeId::parse(code).expect("id")).expect("link");
        }
        let index = KnowledgeIndex::rebuild(&root);
        let graph = KnowledgeGraph::rebuild(&root, &index);
        let mut state = MindmapState::default();
        state.set_current(Some(here.clone()));
        let ctx = egui::Context::default();
        bugis::style::install_fonts(&ctx);
        bugis::Theme::GruvboxDark.apply(&ctx);
        let width = std::env::var("KOVAN_SHOT_WIDTH").ok().and_then(|w| w.parse().ok()).unwrap_or(1400.0);
        let size = egui::vec2(width, 900.0);
        let out_dir = std::env::var_os("KOVAN_SHOT_DIR").map(std::path::PathBuf::from);
        let mut shots = crate::app::headless_shot::Shooter::default();
        let mut frame = |state: &mut MindmapState, events: Vec<egui::Event>, shot: bool| {
            let mut action = None;
            let out = shots.frame_with_events(&ctx, size, events, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    action = state.ui(ui, Some(&root), Some(&index), Some(&graph), None, None);
                });
            });
            let texts: Vec<String> = out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect();
            if let (Some(d), true) = (&out_dir, shot) {
                shots.save(&ctx, out, size, ctx.global_style().visuals.panel_fill, &d.join("mindmap-code.png"));
            }
            (action, texts)
        };
        frame(&mut state, vec![], false);
        for _ in 0..400 {
            if !state.poll_code_reviews(Some(&root)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for _ in 0..4 {
            frame(&mut state, vec![], false);
        }
        let (_, texts) = frame(&mut state, vec![], true);
        for want in ["kinetics::decay", "Mesh.cells", "kinetics::gone", "code", "missing: not in the source"] {
            assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
        }

        // Double-click every card; the two the source has ask for Code Review.
        let cards: Vec<egui::Rect> = ctx.viewport(|v| {
            v.prev_pass
                .widgets
                .layers()
                .flat_map(|(_, ws)| ws.iter())
                .filter(|w| w.sense.senses_drag() && w.sense.senses_click() && w.rect.height() < 120.0 && w.rect.width() > 150.0 && w.rect.width() < 450.0)
                .map(|w| w.rect)
                .collect()
        });
        let mut asked = Vec::new();
        for card in &cards {
            let at = card.center();
            for pressed in [true, false, true, false] {
                let events = vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() },
                ];
                if let (Some(MindmapAction::OpenCodeReview { entry, .. }), _) = frame(&mut state, events, false) {
                    asked.push(entry);
                }
            }
            // Let the double-click window close before the next card.
            for _ in 0..60 {
                frame(&mut state, vec![], false);
            }
        }
        asked.sort();
        assert_eq!(asked, ["src/kinetics.rs::decay", "src/lib.rs::Mesh::cells"], "cards: {cards:?}");

        state.hyperlink_draft = Some((here, "mesh".to_string()));
        for _ in 0..4 {
            frame(&mut state, vec![], false);
        }
        let (_, texts) = frame(&mut state, vec![], false);
        assert!(texts.iter().any(|t| t == "code: crate::Mesh"), "{texts:?}");
    }

    /// Drag and drop end to end, headless: on a map centred on `loops`
    /// with sub-concepts `a` and `b`, dragging one ring card onto the other
    /// moves nothing until the confirmation's Move is pressed, then moves
    /// the dragged concept under the other.
    #[test]
    fn a_dropped_card_asks_before_it_moves() {
        let (_dir, root) = make_root();
        for (path, title) in [("loops", "Loops"), ("loops/a", "Alpha"), ("loops/b", "Beta")] {
            EntityConfig::topic(path.rsplit('/').next().unwrap(), title).save(&root.topics_dir().join(path)).unwrap();
        }
        let mut index = KnowledgeIndex::rebuild(&root);
        let mut graph = KnowledgeGraph::rebuild(&root, &index);
        let mut state = MindmapState::default();
        state.set_current(Some(crate::node_id::NodeId::concept(crate::node_id::Namespace::Library, "loops")));
        let ctx = egui::Context::default();
        bugis::style::install_fonts(&ctx);
        bugis::Theme::GruvboxDark.apply(&ctx);
        let bg = ctx.global_style().visuals.panel_fill;
        let out_dir = std::env::var_os("KOVAN_SHOT_DIR").map(std::path::PathBuf::from);
        let size = egui::vec2(1400.0, 900.0);
        let mut shots = crate::app::headless_shot::Shooter::default();
        // One frame; with KOVAN_SHOT_DIR set and a `shot` name, its picture.
        let mut frame_shot = |state: &mut MindmapState, index: &KnowledgeIndex, graph: &KnowledgeGraph, events: Vec<egui::Event>, shot: Option<&str>| {
            let out = shots.frame_with_events(&ctx, size, events, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = state.ui(ui, Some(&root), Some(index), Some(graph), None, None);
                });
            });
            if let (Some(d), Some(name)) = (&out_dir, shot) {
                shots.save(&ctx, out, size, bg, &d.join(name));
            }
        };
        for _ in 0..3 {
            frame_shot(&mut state, &index, &graph, vec![], None);
        }
        // The two ring cards: the draggable widgets of card size.
        let cards: Vec<egui::Rect> = ctx.viewport(|v| {
            v.prev_pass
                .widgets
                .layers()
                .flat_map(|(_, ws)| ws.iter())
                .filter(|w| w.sense.senses_drag() && w.sense.is_focusable() && w.rect.width() > 300.0 && w.rect.width() < 400.0)
                .map(|w| w.rect)
                .collect()
        });
        assert_eq!(cards.len(), 2, "two ring cards: {cards:?}");
        let (from, to) = (cards[0].center(), cards[1].center());
        let ptr = |pos: egui::Pos2, pressed: Option<bool>| {
            let mut e = vec![egui::Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                e.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
            }
            e
        };
        frame_shot(&mut state, &index, &graph, ptr(from, Some(true)), None);
        for k in 1..=10 {
            let t = k as f32 / 10.0;
            frame_shot(&mut state, &index, &graph, ptr(from + (to - from) * t, None), (k == 10).then_some("mindmap-drop-highlight.png"));
        }
        frame_shot(&mut state, &index, &graph, ptr(to, Some(false)), None);
        frame_shot(&mut state, &index, &graph, vec![], None);
        frame_shot(&mut state, &index, &graph, vec![], Some("mindmap-drop-confirm.png"));
        let drop = state.drop_draft.clone().unwrap_or_else(|| panic!("the drop asks first; pinned {:?}", state.pinned));
        assert_eq!(drop.new_parent.rsplit_once('/').map(|p| p.0), Some("loops"));
        assert_ne!(drop.path, drop.new_parent);
        assert!(root.topics_dir().join(&drop.path).exists(), "nothing moved yet");
        assert!(state.pinned.is_empty(), "the dropped card is not left pinned on its target");

        // Press Move in the confirmation: its first button, left of Cancel.
        let button = ctx.viewport(|v| {
            v.prev_pass
                .widgets
                .layers()
                .filter(|(l, _)| l.id == egui::Id::new("mindmap-drop-move"))
                .flat_map(|(_, ws)| ws.iter())
                .filter(|w| w.sense.senses_click() && w.sense.is_focusable())
                .min_by(|a, b| a.rect.min.x.total_cmp(&b.rect.min.x))
                .map(|w| w.rect)
        });
        let button = button.expect("the Move button is shown");
        frame_shot(&mut state, &index, &graph, ptr(button.center(), Some(true)), None);
        frame_shot(&mut state, &index, &graph, ptr(button.center(), Some(false)), None);
        assert!(state.drop_draft.is_none(), "{}", state.message);
        let name = drop.path.rsplit('/').next().unwrap();
        assert!(root.topics_dir().join(&drop.new_parent).join(name).exists(), "{}", state.message);
        assert!(!root.topics_dir().join(&drop.path).exists());
        index = KnowledgeIndex::rebuild(&root);
        graph = KnowledgeGraph::rebuild(&root, &index);
        let _ = (&index, &graph);
    }

    /// The purple parent card takes drops (maintainer, 2026-12-17: "the
    /// purple parent concept card ... accepts concept drops"). Headless, by
    /// real pointer events: a map centred on `format/tables`, whose one ring
    /// card is `TAB1`; `TAB1` dragged onto the purple `format` card is
    /// highlighted there, asks first through the same confirmation as a
    /// drop on a green card, and on Move goes to `format/tab1` through
    /// `concept_ops`. A drag that ends on empty map pins the card as
    /// before, and a double-click on the purple card still goes up.
    #[test]
    fn a_concept_dropped_on_the_purple_parent_card_moves_up_under_it() {
        let (_dir, root) = make_root();
        for (path, title) in [("format", "format"), ("format/tables", "Tables"), ("format/tables/tab1", "TAB1")] {
            EntityConfig::topic(path.rsplit('/').next().unwrap(), title).save(&root.topics_dir().join(path)).unwrap();
        }
        let index = KnowledgeIndex::rebuild(&root);
        let graph = KnowledgeGraph::rebuild(&root, &index);
        let mut state = MindmapState::default();
        let tables = crate::node_id::NodeId::concept(crate::node_id::Namespace::Library, "format/tables");
        state.set_current(Some(tables.clone()));
        // 100 %: at the fitted zoom of a three-card star, TAB1 sits under
        // the bottom edge.
        state.viewport.zoom = Some(1.0);
        let ctx = egui::Context::default();
        bugis::style::install_fonts(&ctx);
        bugis::Theme::GruvboxDark.apply(&ctx);
        let bg = ctx.global_style().visuals.panel_fill;
        let out_dir = std::env::var_os("KOVAN_SHOT_DIR").map(std::path::PathBuf::from);
        let size = egui::vec2(1400.0, 1200.0);
        let mut shots = crate::app::headless_shot::Shooter::default();
        let mut frame = |state: &mut MindmapState, index: &KnowledgeIndex, graph: &KnowledgeGraph, events: Vec<egui::Event>, shot: Option<&str>| {
            let out = shots.frame_with_events(&ctx, size, events, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = state.ui(ui, Some(&root), Some(index), Some(graph), None, None);
                });
            });
            if let (Some(d), Some(name)) = (&out_dir, shot) {
                shots.save(&ctx, out, size, bg, &d.join(name));
            }
        };
        for _ in 0..3 {
            frame(&mut state, &index, &graph, vec![], None);
        }
        let card_sized = |w: &&egui::WidgetRect| w.rect.width() > 60.0 && w.rect.width() < 400.0 && w.rect.height() > 30.0;
        let widgets = |pick: fn(&egui::WidgetRect) -> bool| -> Vec<egui::Rect> {
            ctx.viewport(|v| v.prev_pass.widgets.layers().flat_map(|(_, ws)| ws.iter()).filter(card_sized).filter(|w| pick(w)).map(|w| w.rect).collect())
        };
        // TAB1, the one ring card (drags); the purple card (clicks, no drag).
        let rings = widgets(|w| w.sense.senses_drag() && w.sense.is_focusable());
        assert_eq!(rings.len(), 1, "TAB1 is the one ring card: {rings:?}");
        // The purple card: card-sized, clicked but never dragged (the
        // centre card is larger).
        // The purple card: card-sized, clicked but never dragged (the
        // centre card is larger). Read again each step: the map may shift
        // while a card is dragged.
        let ring_width = rings[0].width();
        let purple_now = || -> egui::Rect {
            let purples: Vec<egui::Rect> = ctx.viewport(|v| {
                v.prev_pass
                    .widgets
                    .layers()
                    .flat_map(|(_, ws)| ws.iter())
                    .filter(|w| w.sense.senses_click() && !w.sense.senses_drag() && (w.rect.width() - ring_width).abs() < 1.0 && w.rect.height() > 30.0)
                    .map(|w| w.rect)
                    .collect()
            });
            assert_eq!(purples.len(), 1, "one purple parent card: {purples:?}");
            purples[0]
        };
        let ptr = |pos: egui::Pos2, pressed: Option<bool>| {
            let mut e = vec![egui::Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                e.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
            }
            e
        };
        // A drag that ends on empty map pins the card there, as before: no
        // drop, nothing moved.
        let start = rings[0].center();
        let empty = start + egui::vec2(300.0, 0.0);
        frame(&mut state, &index, &graph, ptr(start, Some(true)), None);
        for k in 1..=5 {
            frame(&mut state, &index, &graph, ptr(start + (empty - start) * (k as f32 / 5.0), None), None);
        }
        frame(&mut state, &index, &graph, ptr(empty, Some(false)), None);
        frame(&mut state, &index, &graph, vec![], None);
        assert!(state.drop_draft.is_none(), "empty map is not a drop target");
        assert!(state.pinned.keys().any(|(_, card)| card.ends_with("format/tables/tab1")), "the card is pinned where it was left: {:?}", state.pinned);
        assert!(root.topics_dir().join("format/tables/tab1").exists());
        for _ in 0..40 {
            frame(&mut state, &index, &graph, vec![], None);
        }
        let rings = widgets(|w| w.sense.senses_drag() && w.sense.is_focusable());
        let from = rings[0].center();
        frame(&mut state, &index, &graph, ptr(from, Some(true)), None);
        let mut to;
        for k in 1..=10 {
            let t = k as f32 / 10.0;
            to = purple_now().center();
            frame(&mut state, &index, &graph, ptr(from + (to - from) * t, None), None);
        }
        // Hold over the card until the map stops moving, then the picture.
        for _ in 0..3 {
            to = purple_now().center();
            frame(&mut state, &index, &graph, ptr(to, None), None);
        }
        to = purple_now().center();
        frame(&mut state, &index, &graph, ptr(to, None), Some("mindmap-drop-on-parent-highlight.png"));
        frame(&mut state, &index, &graph, ptr(to, Some(false)), None);
        frame(&mut state, &index, &graph, vec![], None);
        frame(&mut state, &index, &graph, vec![], Some("mindmap-drop-on-parent-confirm.png"));
        let drop = state.drop_draft.clone().unwrap_or_else(|| panic!("the drop on the purple card asks first; pinned {:?}", state.pinned));
        assert_eq!((drop.path.as_str(), drop.new_parent.as_str(), drop.parent_title.as_str()), ("format/tables/tab1", "format", "format"));
        assert!(root.topics_dir().join("format/tables/tab1").exists(), "nothing moved yet");
        assert!(!state.pinned.keys().any(|(_, card)| card.ends_with("format/tables/tab1")), "the dropped card is not left pinned on the purple card");
        assert_eq!(state.current.as_ref(), Some(&tables), "a drop is not a navigation");

        // Move, in the same confirmation as a drop on a green card.
        let button = ctx.viewport(|v| {
            v.prev_pass
                .widgets
                .layers()
                .filter(|(l, _)| l.id == egui::Id::new("mindmap-drop-move"))
                .flat_map(|(_, ws)| ws.iter())
                .filter(|w| w.sense.senses_click() && w.sense.is_focusable())
                .min_by(|a, b| a.rect.min.x.total_cmp(&b.rect.min.x))
                .map(|w| w.rect)
        });
        let button = button.expect("the Move button is shown");
        frame(&mut state, &index, &graph, ptr(button.center(), Some(true)), None);
        frame(&mut state, &index, &graph, ptr(button.center(), Some(false)), None);
        assert!(state.drop_draft.is_none(), "{}", state.message);
        assert!(root.topics_dir().join("format/tab1").exists(), "TAB1 is under format now: {}", state.message);
        assert!(!root.topics_dir().join("format/tables/tab1").exists());

        // The purple card still goes up on a double-click.
        let index = KnowledgeIndex::rebuild(&root);
        let graph = KnowledgeGraph::rebuild(&root, &index);
        for _ in 0..3 {
            frame(&mut state, &index, &graph, vec![], None);
        }
        let at = purple_now().center();
        let mut dbl = ptr(at, Some(true));
        dbl.extend(ptr(at, Some(false)));
        let _ = dbl;
        // egui counts a third click within 0.6 s as a triple, not a
        // double: let the Move click age (40 frames at 1/60 s).
        for _ in 0..40 {
            frame(&mut state, &index, &graph, vec![], None);
        }
        // The pointer comes to rest on the card first, as a hand's does;
        // the map settles after the move once the pointer is over it.
        for _ in 0..5 {
            let at = purple_now().center();
            frame(&mut state, &index, &graph, ptr(at, None), None);
        }
        let at = purple_now().center();
        // Two clicks 0.1 s apart, as a hand makes them.
        for click in 0..2 {
            frame(&mut state, &index, &graph, ptr(at, Some(true)), None);
            frame(&mut state, &index, &graph, ptr(at, Some(false)), None);
            if click == 0 {
                for _ in 0..6 {
                    frame(&mut state, &index, &graph, ptr(at, None), None);
                }
            }
        }
        frame(&mut state, &index, &graph, vec![], None);
        assert_eq!(state.current.as_ref().map(|n| n.path.as_str()), Some("format"), "double-click on the purple card goes up");
    }

    /// The mindmap's "Add hyperlink" and "Add literature" windows keep their
    /// default size however long the names in their lists (#2059;
    /// maintainer, 2026-12-06: the "Add connection…" popup "expands to fill
    /// the whole screen"). Each list row is a button whose text is a name
    /// and its path; egui wraps a button's text in a vertical layout, so a
    /// long name must not widen the window.
    ///
    /// Methodology: a library with a topic and a paper whose names are one
    /// long unbroken token each; check both appear in the window's list,
    /// draw each window four frames in a 1600 pt screen, and read the
    /// window's rect from egui's memory. Pass: it is the 520 pt default
    /// width (`picker_window`), give or take 10 pt.
    ///
    /// Result (2026-12-15): both windows are 520 pt wide (x 540 to 1060)
    /// with the long rows in their lists. This passed before the test was
    /// written: the mindmap windows were already sound, and the PDF
    /// reader's two windows wrap their rows since 2026-12-11
    /// (`the_connection_windows_fit_a_narrow_screen_with_long_text`). The
    /// test pins it.
    #[test]
    #[cfg(all(feature = "gui", not(target_os = "android")))]
    fn the_mindmap_picker_windows_keep_their_size_with_long_names() {
        let (_dir, root) = make_root();
        let long = "a-concept-whose-name-is-one-long-unbroken-token-of-many-characters-indeed";
        EntityConfig::topic(long, long).save(&root.topics_dir().join(long)).unwrap();
        let citekey = "averylongfamilynamewithnobreaksatall2026anequallylongfirsttitleword";
        EntityConfig::paper(CiteKey::parse(citekey).unwrap(), Access::Restricted)
            .save_paper(&root.paper_dir(citekey))
            .unwrap();
        std::fs::write(
            root.bibliography_path(),
            format!("@article{{{citekey},\n  author = {{Averylongfamilynamewithnobreaksatall, A.}},\n  title = {{Anequallylongfirsttitlewordthatgoesonandonwithoutanyspaceatall}},\n  year = {{2026}}\n}}\n"),
        )
        .unwrap();
        let index = KnowledgeIndex::rebuild(&root);
        use crate::autocomplete::{library_candidates, CandidateKind};
        let shown = |kinds: &[CandidateKind], name: &str| {
            library_candidates(&root, &index, "", kinds)
                .iter()
                .any(|c| c.candidate.label.contains(name) || c.candidate.detail.contains(name))
        };
        assert!(shown(&[CandidateKind::Topic, CandidateKind::Project], long), "the long topic is in the hyperlink list");
        assert!(shown(&[CandidateKind::Paper], citekey), "the long citekey is in the literature list");
        const SCREEN_W: f32 = 1600.0;
        for which in ["Add hyperlink", "Add literature"] {
            let mut state = MindmapState::default();
            if which == "Add hyperlink" {
                state.hyperlink_draft = Some((
                    crate::node_id::NodeId::concept(crate::node_id::Namespace::Corpus, crate::corpus::ROOT_TOPIC),
                    String::new(),
                ));
            } else {
                state.literature_draft = Some((long.to_string(), String::new()));
            }
            let ctx = egui::Context::default();
            for _ in 0..4 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(SCREEN_W, 700.0))),
                    ..egui::RawInput::default()
                };
                let _ = ctx.run_ui(input, |ui| {
                    if which == "Add hyperlink" {
                        let _ = state.hyperlink_dialog_ui(ui, Some(&root), Some(&index));
                    } else {
                        let _ = state.literature_dialog_ui(ui, Some(&root), Some(&index));
                    }
                });
            }
            let rect = ctx
                .memory(|m| {
                    m.areas()
                        .visible_layer_ids()
                        .into_iter()
                        .filter(|l| l.order == egui::Order::Middle)
                        .find_map(|l| m.area_rect(l.id))
                })
                .expect("the window was drawn");
            assert!(
                (rect.width() - 520.0).abs() <= 10.0,
                "{which}: the window is {rect:?}, not its 520 pt default width"
            );
        }
    }

    /// A fresh map with no folder open is centred on the corpus root and
    /// shows the 19 IAEA Milestones issues (the brief's acceptance test,
    /// headless; nine Nuclear Engineering branches until 2026-10-06).
    #[test]
    #[cfg(all(feature = "gui", not(target_os = "android")))]
    fn a_fresh_map_shows_the_corpus_with_no_folder() {
        let state = MindmapState::default();
        let (centre, ring) =
            MindmapState::star_cards(None, &std::collections::HashMap::new(), state.current());
        assert_eq!(centre.unwrap().concept.title, crate::corpus::ROOT_TITLE);
        assert_eq!(ring.len(), 19);
        assert_eq!(ring[1].concept.title, "2. Nuclear safety");
    }

    /// The citation cache formats labels as `bib_display` does, sorts a
    /// concept's citations by author/year, falls back to the citekey for a
    /// paper with no BibTeX entry, and re-reads the file when it changes.
    #[test]
    fn citations_come_from_the_cached_bibliography() {
        let (_dir, root) = make_root();
        EntityConfig::topic("htgrs", "HTGRs")
            .save(&root.topics_dir().join("htgrs"))
            .unwrap();
        for key in ["zhang2020later", "abe2010earlier", "nobib2015paper"] {
            EntityConfig::paper(CiteKey::parse(key).unwrap(), Access::Open)
                .with_topics(["htgrs"])
                .save_paper(&root.paper_dir(key))
                .unwrap();
        }
        std::fs::write(
            root.bibliography_path(),
            "@article{zhang2020later, title={Later}, author={Zhang, Wei}, year={2020}}\n\
             @article{abe2010earlier, title={Earlier}, author={Abe, Ken and Oka, Y}, year={2010}}\n",
        )
        .unwrap();
        let index = KnowledgeIndex::rebuild(&root);
        let mut cache = BibCache::default();
        let cites = concept_citations(&index, cache.entries(&root), "htgrs");
        let labels: Vec<String> = cites.iter().map(Citation::label).collect();
        assert_eq!(
            labels,
            ["nobib2015paper", "Abe 2010 — Earlier", "Zhang 2020 — Later"],
            "no-entry paper first (empty author/year), then by author/year"
        );
        assert_eq!(
            bib_display(&root, "abe2010earlier"),
            ("Earlier".into(), "Abe 2010".into())
        );

        // A changed file is picked up (the modification time moves on).
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(
            root.bibliography_path(),
            "@article{nobib2015paper, title={Now Listed}, author={Ng, A}, year={2015}}\n",
        )
        .unwrap();
        let cites = concept_citations(&index, cache.entries(&root), "htgrs");
        assert!(cites.iter().any(|c| c.label() == "Ng 2015 — Now Listed"));
    }

    #[test]
    fn extract_summary_reads_up_to_the_next_heading() {
        let md = "# Title\n\n## Summary\n\nThis is the summary.\nStill the summary.\n\n## Notes\n\nNot the summary.\n";
        assert_eq!(
            extract_summary(md),
            "This is the summary.\nStill the summary."
        );
        assert_eq!(extract_summary("# no summary heading here\n"), "");
    }

    #[test]
    fn bib_display_formats_family_name_and_year() {
        let (_dir, root) = make_root();
        std::fs::write(
            root.bibliography_path(),
            "@article{wang2018multiphysics,\n  author = {Wang, Yan and Lee, Kim},\n  title = {A Study},\n  year = {2018},\n}\n",
        )
        .unwrap();
        let (title, author_year) = bib_display(&root, "wang2018multiphysics");
        assert_eq!(title, "A Study");
        assert_eq!(author_year, "Wang 2018");
    }

    #[test]
    fn bib_display_falls_back_to_the_citekey_with_no_bibliography_entry() {
        let (_dir, root) = make_root();
        let (title, author_year) = bib_display(&root, "unknownkey");
        assert_eq!(title, "unknownkey");
        assert_eq!(author_year, "");
    }

    #[test]
    fn literature_card_counts_artifacts_and_backlinks() {
        let (_dir, root) = make_root();
        EntityConfig::topic("htgrs", "HTGRs")
            .save(&root.topics_dir().join("htgrs"))
            .unwrap();
        EntityConfig::paper(
            CiteKey::parse("wang2018multiphysics").unwrap(),
            Access::Open,
        )
        .with_topics(["htgrs"])
        .save_paper(&root.paper_dir("wang2018multiphysics"))
        .unwrap();
        let mut session = PaperSession::open(&root, "wang2018multiphysics").unwrap();
        session.append_block(
            "# A table\n\n```toml\n[kovan]\nid = \"t1\"\nkind = \"digitised_table\"\ncreated = \"c\"\nmodified = \"m\"\n\n[source]\npage = 1\n```\n",
        );
        session.append_block("## Summary\n\nA hand-written summary.\n");
        session.save_document().unwrap();

        // A second paper that cites the first — the actual source of a
        // backlink (a paper's own classification is an OUTLINK from it,
        // never a backlink to itself).
        EntityConfig::paper(CiteKey::parse("lee2020corrosion").unwrap(), Access::Open)
            .with_topics(["htgrs"])
            .save_paper(&root.paper_dir("lee2020corrosion"))
            .unwrap();
        let mut citer = PaperSession::open(&root, "lee2020corrosion").unwrap();
        citer.append_block("## Notes\n\nBuilds on [@wang2018multiphysics].\n");
        citer.save_document().unwrap();

        let index = KnowledgeIndex::rebuild(&root);
        let graph = KnowledgeGraph::rebuild(&root, &index);
        let card = literature_card(&root, &index, &graph, "wang2018multiphysics");

        assert_eq!(card.table_count, 1);
        assert_eq!(card.topics, vec!["htgrs".to_string()]);
        assert_eq!(
            card.backlink_count, 1,
            "lee2020corrosion's [@wang2018multiphysics] citation is a backlink to this paper"
        );
    }

    /// The **caller** chooses what is created, and it lands in that kind's
    /// own tree.
    ///
    /// ~~`create_subtopic_matches_the_parents_kind`~~ **CHANGED 2026-09-22**:
    /// the kind used to be inferred from the parent, so a project could only
    /// ever be born under another project. The menu now offers "Add project
    /// here…" beside "Add subtopic here…" (maintainer), which means a project
    /// can be started under a topic — including under a **corpus** topic,
    /// whose kind is not a user kind at all and which the old inference
    /// silently read as `Topic`.
    #[test]
    fn create_subtopic_puts_each_kind_in_its_own_tree() {
        let (_dir, root) = make_root();
        EntityConfig::project("outram-park", "Outram Park")
            .save(&root.projects_dir().join("outram-park"))
            .unwrap();
        let index = KnowledgeIndex::rebuild(&root);

        create_subtopic(
            &root,
            &index,
            "outram-park",
            "Sub Effort",
            EntityKind::Project,
        )
        .unwrap();
        assert!(EntityConfig::is_entity(
            &root.projects_dir().join("outram-park").join("sub-effort")
        ));

        create_subtopic(&root, &index, "", "New Topic", EntityKind::Topic).unwrap();
        assert!(EntityConfig::is_entity(
            &root.topics_dir().join("new-topic")
        ));

        // A project started under a topic: the new entity goes in the
        // projects tree at the mirrored path, not beside the topic.
        create_subtopic(
            &root,
            &index,
            "new-topic",
            "Side Quest",
            EntityKind::Project,
        )
        .unwrap();
        assert!(EntityConfig::is_entity(
            &root.projects_dir().join("new-topic").join("side-quest")
        ));
    }

    #[test]
    fn create_subtopic_rejects_an_empty_name() {
        let (_dir, root) = make_root();
        let index = KnowledgeIndex::rebuild(&root);
        assert!(create_subtopic(&root, &index, "", "   ", EntityKind::Topic).is_err());
    }
}

/// A search-and-pick window (Add connection, Connections, Add hyperlink, Add
/// literature): it opens centred, as #281 asked of every prompt, but can be
/// moved and resized, and its list stretches with it (maintainer,
/// 2026-10-12: "I also want the windows to be resizable"). GUI drawing code
/// (exempt from the test rule): it only configures an `egui::Window`.
#[cfg(all(feature = "gui", not(target_os = "android")))]
pub(crate) fn picker_window(
    title: impl Into<egui::WidgetText>,
    ctx: &egui::Context,
) -> egui::Window<'static> {
    egui::Window::new(title)
        .collapsible(false)
        .resizable(true)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .default_size(egui::vec2(520.0, 420.0))
        .min_size(egui::vec2(280.0, 200.0))
        .constrain(true)
}

/// The height a picker's list may take, leaving `below` for the rows under
/// it, so the list grows with the window instead of a fixed cap. GUI drawing
/// code (exempt).
///
/// ~~At least 80 pt~~ **CHANGED 2026-12-11:** at least one row. The list
/// is laid out at this height whatever the window, so its floor is a floor
/// on the window: at 80 pt the "Add connection…" window could not be
/// dragged shorter than about 243 pt, above its own 200 pt minimum, and
/// snapped back when let go (maintainer: "Won't shrink by drag"). The list
/// scrolls, so one row loses nothing.
#[cfg(all(feature = "gui", not(target_os = "android")))]
pub(crate) fn picker_list_height(ui: &egui::Ui, below: f32) -> f32 {
    (ui.available_height() - below).max(ui.spacing().interact_size.y)
}
