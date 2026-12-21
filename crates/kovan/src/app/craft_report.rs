// SPDX-License-Identifier: AGPL-3.0-only
//! The Craft Report page (#2103, epic #2115): the entry screen (#2105) and
//! the six stages over one report, plus Give Peer Review (#2118).
//!
//! ~~Each stage says "coming soon" (2026-12-16, first pass).~~ **CHANGED
//! 2026-12-16 (maintainer: "build backends for the new craft paper … And
//! wire it in"):** the stages work, over
//! `kovan_core::research::report` (the model and every edit, as
//! `ResearchCommand::Report`) and `kovan::report` (folders, archives,
//! reviewer documents). This module only draws and turns clicks into those
//! commands; it holds no report data of its own beyond edit buffers.
//!
//! ~~What is not built yet, and says so on the page: drag and drop (buttons
//! move nodes and evidence instead), Save to Concept Map and linking to the
//! existing map (#2109), and reading a reviewer's DOCX or PDF into comments
//! (the original is kept; its text is pasted in).~~ **BUILT 2026-12-16**
//! (maintainer: "build the stuff u mentioned is not built yet"): drag and
//! drop of storyline nodes and evidence rows (the arrows stay), Save to
//! Concept Map and Link to Existing Concept Map (#2109), concept hints and
//! Store Concept (#2112), reading a reviewer's DOCX, PDF or text into the
//! paste box and DOCX comments into the split list, and linking a paper
//! ingested from stage 2b to the selected claim.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use petir::mathf::RealMath;
use kovan_core::artifact::relation::RelationKind;
use kovan_core::research::report::{
    self, Assessment, Item, Preset, Preview, PreviewMode, Question, Report, ReportCommand, ResponseKind, Role, Scale,
    Section, Stance, Triage, Work, EVIDENCE_KINDS, PEER_REVIEW_DOC,
};
use kovan_core::workspace::DocKey;

use crate::autocomplete::{library_candidates, CandidateKind, LibraryCandidate};
use crate::index::KnowledgeIndex;
use crate::report as store;
use crate::root::KovanRoot;

use super::equation_render::EquationPreview;
use super::kvim_editor::{EditorSignal, KvimEditorState};
use super::theme;

/// The report-writing stages, in the order the page lists them (#2103).
pub(super) const STAGES: [&str; 7] = [
    "1. Dump Results",
    "2a. Craft Narrative",
    "2b. Literature Review",
    "3. Results & Discussion",
    "4. Final Framing",
    "5. Respond to Peer Review",
    "Give Peer Review",
];

/// The stage a report is open on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Stage {
    Dump,
    #[default]
    Narrative,
    Literature,
    Results,
    Framing,
    Respond,
}

impl Stage {
    const ALL: [Stage; 6] =
        [Stage::Dump, Stage::Narrative, Stage::Literature, Stage::Results, Stage::Framing, Stage::Respond];

    fn label(self) -> &'static str {
        match self {
            Stage::Dump => STAGES[0],
            Stage::Narrative => STAGES[1],
            Stage::Literature => STAGES[2],
            Stage::Results => STAGES[3],
            Stage::Framing => STAGES[4],
            Stage::Respond => STAGES[5],
        }
    }
}

/// What the page asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CraftAction {
    /// Pick a CSV or PNG result to add as a dataset (#2136).
    PickResult,
    /// Pick a reviewer's document to keep.
    PickReviewerDocument,
    /// Pick (or create) a Give Peer Review folder.
    PickPeerFolder,
    /// Pick the confidential manuscript to read.
    PickManuscript,
    /// Open a piece of evidence: a paper, or a paper then its artifact.
    OpenEvidence { citekey: String, artifact: Option<String> },
    /// Start the library's ingest (#2108 step 2).
    Ingest,
    /// Show the open report (from the Peer Review page).
    ShowReport,
    /// Go to a concept on the KOVAN Concept Map (#2109): its topic path.
    GoToConcept(String),
    /// Choose where to save the bibliography (#2132): the save dialog
    /// opens in `dir` with `file_name` suggested.
    SaveBibliography { dir: std::path::PathBuf, file_name: String },
    /// Choose where to save the previewed graph as a PNG (#2136), with
    /// `file_name` suggested. Only that file is written.
    SaveGraph { file_name: String },
}

/// The screenshot request that carries a graph export (#2136).
const GRAPH_SHOT: &str = "kovan-craft-graph";

/// The width below which Dump Results stacks its list and preview (#2136).
const DUMP_COLUMNS_MIN: f32 = 700.0;

/// The narrowest a Narrative wizard column may be before they stack.
const NARRATIVE_COLUMN_MIN: f32 = 340.0;

/// A Narrative column's heading (#2135).
fn column_title(section: Section) -> &'static str {
    match section {
        Section::Narrative => "Introduction / literature review",
        other => other.label(),
    }
}

/// The line under a Narrative column's heading: why it sits where it does
/// (maintainer, 2026-12-16).
fn column_note(section: Section) -> &'static str {
    match section {
        Section::ResultsDiscussion => "Second, because it is the easiest to offload.",
        Section::Methods => "Deliberately third: finalised once the results are.",
        _ => "Why the work matters, and what others have done.",
    }
}

/// `section`'s storyline row as a fold, open by default (maintainer,
/// 2026-12-21: each row "needs to be able to be vertically collapsed").
/// One id per section, so a row folded in the full view stays folded under
/// Headlines only. `columns` is how many storylines the report has.
fn storyline_fold(section: Section, columns: usize) -> egui::CollapsingHeader {
    let title = match columns {
        1 => "Storyline".to_string(),
        _ => format!("Storyline: {}", column_title(section)),
    };
    egui::CollapsingHeader::new(egui::RichText::new(title).strong())
        .id_salt(("craft-storyline-fold", section.label()))
        .default_open(true)
}

/// A storyline node being dragged (#2107).
struct NodeDrag(String);

/// An evidence link being dragged to another claim (#2108): `(from, target)`.
struct LinkDrag(String, String);

/// The sibling index a node dragged to gap `slot` (0 = before the first of
/// `count` main nodes, `count` = after the last) lands at, given where it
/// is now among them (`from`): moving it out first shifts the later gaps.
pub(super) fn drop_index(from: Option<usize>, slot: usize) -> usize {
    match from {
        Some(f) if f < slot => slot - 1,
        Some(_) | None => slot,
    }
}

/// A concept's topic path from its node string, `collection:<path>`.
pub(super) fn concept_path(concept: &str) -> &str {
    concept.strip_prefix("collection:").unwrap_or(concept)
}

/// Where an evidence target opens: `paper:<citekey>` opens the paper,
/// `artifact:<citekey>#<id>` the paper then the artifact; anything else
/// (a topic, a dataset in this report) opens nothing here.
pub(super) fn evidence_opens(target: &str) -> Option<(String, Option<String>)> {
    if let Some(key) = target.strip_prefix("paper:") {
        return Some((key.to_string(), None));
    }
    if let Some(rest) = target.strip_prefix("artifact:") {
        return match rest.split_once('#') {
            Some((key, id)) if !key.is_empty() && !id.is_empty() => Some((key.to_string(), Some(id.to_string()))),
            Some(_) | None => None,
        };
    }
    None
}

/// One line under the preset picker: what the preset is for.
fn preset_hint(p: Preset) -> &'static str {
    match p {
        Preset::ScientificJournal => "A paper: narrative, literature, results, then introduction, conclusion and abstract.",
        Preset::BusinessManagement => "A brief for decision makers: the problem, your contribution and next steps first.",
        Preset::FundingProgress => "A progress report to a funder: aims, progress against them, and what comes next.",
    }
}

/// The time now, for a command's `created`/`modified`.
fn now() -> String {
    kovan_common::review::signed_at::now_utc()
}

/// Today as `YYYYMMDD`, for an archive's name.
fn today() -> String {
    now().chars().take(10).filter(|c| *c != '-').collect()
}

/// The page's state: which report is open, and edit buffers.
#[derive(Default)]
pub(super) struct CraftReportState {
    new_title: String,
    new_preset: Preset,
    search: String,
    open: Option<String>,
    report: Option<Report>,
    stage: Stage,
    selected: Option<String>,
    /// Heading and body buffers, by item id.
    buffers: HashMap<String, (String, String)>,
    /// A node just added empty, whose heading takes the keyboard focus
    /// when it is next drawn, so the researcher types at once.
    focus: Option<String>,
    /// The report title being edited in place (#2131); `None` when not.
    retitle: Option<String>,
    /// The bibliography waiting for the save dialog's answer (#2132).
    pending_bibliography: Option<store::Bibliography>,
    /// The folder the bibliography was last saved to, where the dialog
    /// opens next time.
    bibliography_dir: Option<std::path::PathBuf>,
    /// New-answer buffers, by wizard question key.
    new_answer: HashMap<String, String>,
    headlines_only: bool,
    framing: Section,
    dataset: Option<String>,
    preview: Option<(String, Preview)>,
    csv: Option<(String, String)>,
    /// The selected PNG result's texture, or why it cannot be shown
    /// (#2136), by dataset id; decoded once when the dataset is selected.
    image: Option<(String, Result<egui::TextureHandle, String>)>,
    /// Where the graph was last drawn, in points: what an export captures.
    graph_rect: Option<egui::Rect>,
    /// A graph export waiting for its screenshot: the file to write and
    /// whether the screenshot has been asked for.
    pending_graph: Option<(PathBuf, bool)>,
    evidence_query: String,
    evidence_kind: Option<RelationKind>,
    candidates: Option<(String, Vec<LibraryCandidate>)>,
    review_round: u32,
    reviewer: String,
    paste: String,
    split: Vec<String>,
    task_text: String,
    task_comments: Vec<String>,
    triage: HashMap<String, Triage>,
    message: String,
    peer: Option<PathBuf>,
    peer_report: Option<Report>,
    peer_step: u8,
    peer_page: u32,
    peer_mpage: String,
    peer_mline: String,
    peer_text: String,
    /// The Save to Concept Map confirmation is showing (#2109).
    confirm_save: bool,
    /// The dataset whose Delete is waiting for its confirmation in Dump
    /// Results (2026-12-17, maintainer: "a way to delete my datasets ...
    /// like a delete button").
    confirm_dataset_delete: Option<String>,
    /// The dataset whose Manage connections panel is open in Dump Results
    /// (maintainer, 2026-12-21: "[delete button] [name] [empty space]
    /// [manage connections] ... add or delete connections for the nodes
    /// and subnodes under results and discussion").
    manage_connections: Option<String>,
    /// The equation being written in Dump Results, when its editor is
    /// showing (maintainer, 2026-12-21: "write equation ... a kvim editor
    /// on the left and equation preview on the right").
    equation: Option<EquationDraft>,
    /// The typeset preview of the selected `.tex` dataset.
    tex_preview: EquationPreview,
    /// The report (slug) whose Delete on All Reports is waiting for its
    /// confirmation (maintainer, 2026-12-17: "Each report in ... Existing
    /// Reports should have its own Delete button").
    confirm_report_delete: Option<String>,
    /// The Link to Existing Concept Map search (#2109).
    concept_query: String,
    /// `(report slug, claim id)` waiting for an ingest from stage 2b; the
    /// paper ingested next is linked to it as `related_to`.
    ingest_claim: Option<(String, String)>,
    /// Undo and Redo for the open report.
    history: store::History,
    /// The All Reports page is showing over the open report (#2125).
    home: bool,
}

/// An equation open in Dump Results' editor (2026-12-21).
struct EquationDraft {
    /// The dataset it is saved as; `None` until its first save.
    id: Option<String>,
    /// Its name, the dataset's heading.
    name: String,
    /// The Kvim buffer holding the LaTeX body.
    kvim: KvimEditorState,
    /// The live preview of the buffer.
    preview: EquationPreview,
    /// Why the last save or `:q` did not go through.
    note: String,
}

impl EquationDraft {
    /// A draft of `id` (or a new equation) named `name`, holding `body`;
    /// a new one starts in Insert mode, ready to type.
    fn new(id: Option<String>, name: String, body: &str) -> Self {
        let mut kvim = KvimEditorState::default();
        kvim.load_text(body);
        if id.is_none() {
            kvim.begin_insert();
        }
        Self { id, name, kvim, preview: EquationPreview::default(), note: String::new() }
    }
}

/// The equation editor's preview column: the typeset buffer, scrolling,
/// and the credit for what typesets it.
///
/// GUI drawing code, exempt from the reaching-test rule; drawn by
/// `write_equation_saves_a_tex_dataset_and_goes_back`.
fn equation_preview_column(ui: &mut egui::Ui, draft: &mut EquationDraft) {
    ui.label(theme::prominent("Preview"));
    let text = draft.kvim.text();
    egui::ScrollArea::vertical().id_salt("craft-equation-preview").auto_shrink([false, false]).max_height(ui.available_height() - 40.0).show(ui, |ui| {
        draft.preview.ui(ui, &text);
    });
    equation_credits(ui);
}

/// The credit for the equation preview (maintainer, 2026-12-21: "be sure
/// to credit them properly in KOVAN"): each project, its authors, licence
/// and home page. `NOTICE` holds the same, with the licence texts.
///
/// GUI drawing code, exempt from the reaching-test rule; drawn by
/// `write_equation_saves_a_tex_dataset_and_goes_back`.
fn equation_credits(ui: &mut egui::Ui) {
    egui::CollapsingHeader::new(theme::metadata("Typeset live by Typst and MiTeX, in STIX Two. Credits"))
        .id_salt("craft-equation-credits")
        .show(ui, |ui| {
            for (name, who, licence, url) in EQUATION_CREDITS {
                ui.horizontal_wrapped(|ui| {
                    ui.hyperlink_to(theme::supporting(name), url);
                    ui.label(theme::metadata(format!("{who}. {licence}.")));
                });
            }
            ui.add(egui::Label::new(theme::metadata(
                "The preview is MiTeX's reading of the LaTeX; the saved .tex, compiled by LaTeX, is the authority.",
            )).wrap());
        });
}

/// `(project, authors, licence, home page)` for [`equation_credits`].
const EQUATION_CREDITS: [(&str, &str, &str, &str); 3] = [
    ("Typst 0.15.1", "The Typst Project Developers", "Apache-2.0", "https://github.com/typst/typst"),
    ("MiTeX 0.2.4", "Myriad-Dreamin, OrangeX4, Enter-tainer and the MiTeX contributors", "Apache-2.0; its Typst scope vendored and adapted to Typst 0.15", "https://github.com/mitex-rs/mitex"),
    ("STIX Two Math and Text 2.13", "The STIX Fonts Project Authors; STIX Fonts is a trademark of the IEEE", "SIL Open Font License 1.1", "https://github.com/stipub/stixfonts"),
];

impl CraftReportState {
    /// Open report `slug`.
    pub(super) fn open_report(&mut self, root: &KovanRoot, slug: &str) {
        self.home = false;
        self.open = Some(slug.to_string());
        self.buffers.clear();
        self.selected = None;
        self.dataset = None;
        self.preview = None;
        self.csv = None;
        self.image = None;
        self.ingest_claim = None;
        self.confirm_save = false;
        self.confirm_dataset_delete = None;
        self.manage_connections = None;
        self.equation = None;
        self.history.clear();
        self.reload(root);
    }

    /// The library's files were replaced (Repository management's Undo
    /// changes): forget the edit buffers and Undo history, and reread the
    /// report, or go back to the list when it no longer exists.
    pub(super) fn files_replaced(&mut self, root: &KovanRoot) {
        self.buffers.clear();
        self.history.clear();
        self.message.clear();
        if let Some(slug) = &self.open {
            if !store::report_dir(root, slug).join(report::REPORT_DOC).is_file() {
                self.open = None;
            }
        }
        self.reload(root);
    }

    fn reload(&mut self, root: &KovanRoot) {
        match &self.open {
            Some(slug) => match store::load(root, slug) {
                Ok(r) => self.report = Some(r),
                Err(e) => {
                    self.message = e.to_string();
                    self.report = None;
                }
            },
            None => self.report = None,
        }
    }

    /// Apply `command` and reread the report; the id it added, if one.
    fn run(&mut self, root: &KovanRoot, command: ReportCommand) -> Option<String> {
        let before = self.report.clone();
        let slug = self.open.clone().unwrap_or_default();
        let before_text = store::report_text(root, &slug).ok();
        let out = match store::apply(root, command.clone()) {
            Ok(added) => {
                self.message.clear();
                let empty = match &command {
                    ReportCommand::AddNode { heading, .. } => heading.is_empty(),
                    ReportCommand::AddTemplateNode { .. } => true,
                    _ => false,
                };
                if empty {
                    self.focus = added.clone();
                }
                if self.follow_map(root, before.as_ref(), &command, added.as_deref()) {
                    // Undo cannot take back the concept map.
                    self.history.clear();
                } else if let (Some(b), Ok(a)) = (before_text, store::report_text(root, &slug)) {
                    self.history.record(b, a);
                }
                added
            }
            Err(e) => {
                self.message = e.to_string();
                None
            }
        };
        self.reload(root);
        out
    }

    /// Keep stored concepts in step with the report (#2109): a node added
    /// to a saved storyline is stored too; a stored node's new heading
    /// renames its concept; evidence newly linked to a stored node becomes
    /// a relation on the map. Deleting a node leaves its concept: the map
    /// is authoritative once saved. Whether it changed the map.
    fn follow_map(&mut self, root: &KovanRoot, before: Option<&Report>, command: &ReportCommand, added: Option<&str>) -> bool {
        let Some(before) = before else { return false };
        let Some(slug) = self.open.clone() else { return false };
        match command {
            ReportCommand::AddNode { parent, section, .. } if before.header.fields.saved == Some(true) => {
                // A subnode takes its parent's section (kovan-core); since
                // #2135 every storyline of a saved report is on the map.
                let section = match parent.as_deref().and_then(|p| before.get(p)) {
                    Some(p) => p.fields.section.unwrap_or_default(),
                    None => *section,
                };
                if !store::on_the_map(before, section) {
                    return false;
                }
                if let Some(id) = added {
                    if let Err(e) = store::store_concepts(root, &slug, &[id.to_string()], false, &now()) {
                        self.message = e.to_string();
                    }
                    return true;
                }
                false
            }
            ReportCommand::EditNode { id, heading: Some(h), .. } => {
                if let Some(c) = before.get(id).and_then(|i| i.fields.concept.clone()) {
                    if let Err(e) = store::rename_stored_concept(root, &c, h) {
                        self.message = e.to_string();
                    }
                    return true;
                }
                false
            }
            ReportCommand::Link { from, target, kind, .. } => {
                let item = before.get(from);
                let concept = item.and_then(|i| i.fields.concept.clone());
                let new = item.map(|i| !i.links.iter().any(|(t, _)| t == target)).unwrap_or(false);
                if let (Some(c), true) = (concept, new && evidence_opens(target).is_some()) {
                    if let Err(e) = crate::relation::add_connection(root, target, &c, *kind) {
                        self.message = format!("linked in the report, but not on the concept map: {e}");
                    }
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    /// Undo (or, with `redo`, Redo) a step of the open report.
    fn step_history(&mut self, root: &KovanRoot, redo: bool) {
        let Some(slug) = self.open.clone() else { return };
        let done = if redo { self.history.redo(root, &slug) } else { self.history.undo(root, &slug) };
        match done {
            Ok(()) => self.message.clear(),
            Err(e) => self.message = format!("{e}; the report changed outside this page, so Undo history was cleared"),
        }
        self.buffers.clear();
        self.reload(root);
    }

    /// Save the whole storyline to the concept map (#2109).
    fn save_to_map(&mut self, root: &KovanRoot) {
        let Some(slug) = self.open.clone() else { return };
        self.history.clear();
        self.message = match store::save_to_concept_map(root, &slug, &now()) {
            Ok(st) => saved_message(&st),
            Err(e) => e.to_string(),
        };
        self.reload(root);
    }

    /// Store one node as a concept (#2112 Store Concept).
    fn store_one(&mut self, root: &KovanRoot, id: &str) {
        let Some(slug) = self.open.clone() else { return };
        self.history.clear();
        self.message = match store::store_concepts(root, &slug, &[id.to_string()], false, &now()) {
            Ok(st) => saved_message(&st),
            Err(e) => e.to_string(),
        };
        self.reload(root);
    }

    /// After an ingest the app reports `citekey`: if one was started from
    /// stage 2b, link the paper to the claim selected then, as
    /// `related_to` (the researcher refines the kind afterwards).
    pub(super) fn link_ingested(&mut self, root: &KovanRoot, citekey: &str) {
        let Some((slug, claim)) = self.ingest_claim.take() else { return };
        if self.open.as_deref() != Some(slug.as_str()) {
            return;
        }
        let target = crate::graph::paper_node(citekey);
        self.run(root, ReportCommand::Link { doc: self.doc(), from: claim, target, kind: RelationKind::RelatedTo, now: now() });
    }

    fn doc(&self) -> DocKey {
        store::doc_key(self.open.as_deref().unwrap_or("-"))
    }

    /// Create a report and open it.
    pub(super) fn create(&mut self, root: &KovanRoot, title: &str, preset: Preset) -> Option<String> {
        match store::create(root, title, preset, &now()) {
            Ok(slug) => {
                self.open_report(root, &slug);
                let sections: &[Section] = match preset {
                    Preset::BusinessManagement => &[Section::Brief, Section::Narrative],
                    Preset::ScientificJournal => Section::narrative_columns(preset),
                    Preset::FundingProgress => &[Section::Narrative],
                };
                for s in sections {
                    self.run(root, ReportCommand::Scaffold { doc: self.doc(), section: *s, now: now() });
                }
                Some(slug)
            }
            Err(e) => {
                self.message = e.to_string();
                None
            }
        }
    }

    /// A result file the user picked or dropped, a CSV (#2106) or a PNG
    /// (#2136), becomes a report artifact and is selected; one the report
    /// already holds, byte for byte, is selected instead of added again.
    pub(super) fn import_result(&mut self, root: &KovanRoot, path: &Path) {
        let Some(slug) = self.open.clone() else { return };
        let id = match store::plan_result_import(root, &slug, path, &now()) {
            Ok(store::ResultImport::Existing(id)) => {
                self.message = format!("{} is already in this report; selected it", path.display());
                Some(id)
            }
            Ok(store::ResultImport::Add(command)) => self.run(root, command),
            Err(e) => {
                self.message = e.to_string();
                None
            }
        };
        if id.is_some() {
            self.dataset = id;
            self.preview = None;
            self.csv = None;
            self.image = None;
        }
    }

    /// Whether a dropped CSV or PNG goes to this page: a report is open on
    /// Dump Results (#2136).
    pub(super) fn takes_results(&self) -> bool {
        self.open.is_some() && !self.home && self.stage == Stage::Dump
    }

    /// The save dialog chose where the graph goes (#2136): capture it at
    /// the next frame it is drawn.
    pub(super) fn save_graph(&mut self, path: &Path) {
        self.pending_graph = Some((path.to_path_buf(), false));
    }

    /// Drive a graph export (#2136): ask for a screenshot once the graph
    /// has been drawn, then, when it arrives, write the graph's part of it
    /// as a PNG. Nothing is written into the report.
    pub(super) fn graph_export_step(&mut self, ctx: &egui::Context) {
        let Some((path, asked)) = self.pending_graph.clone() else { return };
        let Some(rect) = self.graph_rect else {
            self.pending_graph = None;
            self.message = "Show a dataset's graph to export it".into();
            return;
        };
        if !asked {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(GRAPH_SHOT)));
            self.pending_graph = Some((path, true));
            return;
        }
        let shot = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, user_data, .. }
                    if user_data.data.as_ref().and_then(|d| d.downcast_ref::<&str>()) == Some(&GRAPH_SHOT) =>
                {
                    Some(image.clone())
                }
                _ => None,
            })
        });
        let Some(image) = shot else { return };
        self.pending_graph = None;
        self.message = match graph_png(&image, rect, ctx.pixels_per_point()) {
            Ok(bytes) => match std::fs::write(&path, bytes) {
                Ok(()) => format!("Graph saved to {}", path.display()),
                Err(e) => format!("{}: {e}", path.display()),
            },
            Err(e) => e,
        };
    }

    /// A reviewer document the user picked is kept unchanged (#2117 §9.1);
    /// its text (DOCX, PDF or plain text, read locally) is put in the paste
    /// box, and a DOCX's comments in the list to add.
    pub(super) fn keep_reviewer_document(&mut self, root: &KovanRoot, path: &Path) {
        let Some(slug) = self.open.clone() else { return };
        let round = self.review_round.max(1);
        match store::keep_reviewer_document(root, &slug, round, path) {
            Ok(rel) => {
                self.message = match store::reviewer_text(path) {
                    Ok(t) => {
                        self.paste = t.body;
                        let n = t.comments.len();
                        for (author, text) in t.comments {
                            self.split.push(if author.is_empty() { text } else { format!("{author}: {text}") });
                        }
                        if n > 0 {
                            format!("Kept {rel}; its {n} Word comments are listed below, and its text is in the box.")
                        } else {
                            format!("Kept {rel}; its text is below, ready to split into comments.")
                        }
                    }
                    Err(e) => format!("Kept {rel} unchanged, but could not read its text ({e}). Paste its comments below."),
                };
            }
            Err(e) => self.message = e.to_string(),
        }
    }

    /// A Give Peer Review folder the user picked: opened, or created with
    /// its `review.md` when it has none.
    pub(super) fn open_peer_folder(&mut self, dir: &Path) {
        if !dir.join(PEER_REVIEW_DOC).is_file() {
            let title = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if let Err(e) = store::create_peer_review(dir, &title, &now()) {
                self.message = e.to_string();
                return;
            }
        }
        self.peer = Some(dir.to_path_buf());
        self.peer_step = 0;
        self.reload_peer();
    }

    fn reload_peer(&mut self) {
        self.peer_report = match &self.peer {
            Some(dir) => match store::load_peer_review(dir) {
                Ok(r) => Some(r),
                Err(e) => {
                    self.message = e.to_string();
                    None
                }
            },
            None => None,
        };
    }

    /// Whether a Give Peer Review is open.
    pub(super) fn peer_active(&self) -> bool {
        self.peer.is_some()
    }

    /// Draw the page.
    ///
    /// GUI drawing code, exempt from the reaching-test rule; reached by the
    /// headless test below.
    pub(super) fn ui(&mut self, ui: &mut egui::Ui, root: Option<&KovanRoot>, index: Option<&KnowledgeIndex>) -> Option<CraftAction> {
        theme::reading_style(ui);
        let mut action = None;
        if !self.message.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &self.message);
        }
        let Some(root) = root else {
            ui.label(theme::page_heading("All Reports"));
            ui.label("Open or create a library (Consolidate Knowledge → Open library) to write a report. Give Peer Review needs no library: it is under the Peer Review tab.");
            return action;
        };
        if self.open.is_some() && self.report.is_none() {
            self.reload(root);
        }
        if self.editing() {
            self.report_ui(ui, root, index, &mut action);
        } else {
            self.entry_ui(ui, root);
        }
        action
    }

    /// Whether a report's stages are showing (not the All Reports page).
    pub(super) fn editing(&self) -> bool {
        self.open.is_some() && self.report.is_some() && !self.home
    }

    /// The title of the open report, if one is open: what the second row's
    /// "Current paper" tab shows, and whether it is enabled (maintainer,
    /// 2026-12-21: "grey it out if no paper is currently open").
    pub(super) fn open_title(&self) -> Option<String> {
        match (&self.open, &self.report) {
            (Some(_), Some(r)) => Some(r.title().to_string()),
            _ => None,
        }
    }

    /// Show the open report's stages as they were left ("Current paper",
    /// as the All Reports page's Continue does); nothing without one.
    pub(super) fn show_open_report(&mut self) {
        if self.open_title().is_some() {
            self.home = false;
        }
    }

    /// Show the All Reports page; the open report stays open behind it
    /// (#2125: returning Home does not close or reset the report).
    pub(super) fn go_home(&mut self) {
        self.home = true;
    }

    /// #2105, #2125: the **All Reports** page. Create on the left, the
    /// existing reports on the right; an open report stays open behind it
    /// and is offered first. Peer Review and the Bibliography are tabs
    /// (#2125), not buttons here.
    fn entry_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot) {
        ui.label(theme::page_heading("All Reports"));
        if let Some(r) = &self.report {
            let title = r.title().to_string();
            ui.horizontal_wrapped(|ui| {
                if ui.add(theme::button(format!("Continue: {title}"))).on_hover_text("Back to the report you were working on, as you left it").clicked() {
                    self.home = false;
                }
            });
        }
        ui.add_space(8.0);
        let width = ui.available_width().min(theme::type_scale::MAX_CONTENT_WIDTH);
        ui.allocate_ui(egui::vec2(width, 0.0), |ui| {
            if ui.available_width() < 720.0 {
                self.create_section(ui, root);
                ui.add_space(12.0);
                self.reports_section(ui, root);
            } else {
                ui.columns(2, |cols| {
                    self.create_section(&mut cols[0], root);
                    self.reports_section(&mut cols[1], root);
                });
            }
        });
    }

    /// The Peer Review workspace (#2125): Give Peer Review (#2118) and
    /// Respond to Peer Review (#2117), both the existing workflows.
    ///
    /// GUI drawing code, exempt from the reaching-test rule; reached by the
    /// headless test below.
    pub(super) fn peer_review_page(&mut self, ui: &mut egui::Ui, root: Option<&KovanRoot>) -> Option<CraftAction> {
        theme::reading_style(ui);
        let mut action = None;
        if !self.message.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &self.message);
        }
        ui.label(theme::page_heading("Peer Review"));
        ui.label(theme::supporting("Reviewer comments and manuscripts are confidential: nothing here is sent anywhere."));
        ui.add_space(8.0);
        let width = ui.available_width().min(theme::type_scale::MAX_CONTENT_WIDTH);
        ui.allocate_ui(egui::vec2(width, 0.0), |ui| {
            if ui.available_width() < 720.0 {
                self.give_section(ui, &mut action);
                ui.add_space(12.0);
                self.respond_section(ui, root, &mut action);
            } else {
                ui.columns(2, |cols| {
                    self.give_section(&mut cols[0], &mut action);
                    self.respond_section(&mut cols[1], root, &mut action);
                });
            }
        });
        action
    }

    /// All Reports, left: Create New Report. GUI drawing code (exempt;
    /// reached by the headless tests).
    fn create_section(&mut self, ui: &mut egui::Ui, root: &KovanRoot) {
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(16)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(theme::section_heading("Create New Report"));
            ui.add_space(8.0);
            ui.label("Working title");
            ui.add(egui::TextEdit::singleline(&mut self.new_title).hint_text("what the report is about").min_size(egui::vec2(0.0, 32.0)).desired_width(f32::INFINITY));
            ui.add_space(6.0);
            ui.label("Communication preset");
            egui::ComboBox::from_id_salt("craft-preset")
                .selected_text(self.new_preset.label())
                .width(ui.available_width().min(360.0))
                .show_ui(ui, |ui| {
                    for p in Preset::ALL {
                        ui.selectable_value(&mut self.new_preset, p, p.label());
                    }
                });
            ui.label(theme::supporting(preset_hint(self.new_preset)));
            ui.add_space(10.0);
            if ui.add(theme::primary_button(ui, "Create Report")).clicked() {
                let (title, preset) = (self.new_title.clone(), self.new_preset);
                if self.create(root, &title, preset).is_some() {
                    self.new_title.clear();
                }
            }
        });
    }

    /// All Reports, right: Existing Reports. GUI drawing code (exempt).
    fn reports_section(&mut self, ui: &mut egui::Ui, root: &KovanRoot) {
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(16)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(theme::section_heading("Existing Reports"));
            ui.add_space(8.0);
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("search by title").min_size(egui::vec2(0.0, 32.0)).desired_width(f32::INFINITY));
            let mut reports: Vec<(i32, store::ReportEntry)> = store::list(root)
                .into_iter()
                .filter_map(|r| {
                    if self.search.trim().is_empty() {
                        Some((0, r))
                    } else {
                        crate::fuzzy::fuzzy_score(&self.search, &r.title).map(|s| (s, r))
                    }
                })
                .collect();
            reports.sort_by(|a, b| b.0.cmp(&a.0));
            if reports.is_empty() {
                ui.label(theme::supporting("No reports yet: create one with Create Report."));
            }
            let mut open = None;
            // No inner scroll area: the page scrolls, and a nested one
            // clipped all but the first report (#2125 visual check).
            {
                for (_, r) in &reports {
                    let current = self.open.as_deref() == Some(r.slug.as_str());
                    let mut ask = false;
                    let row = ui
                        .horizontal(|ui| {
                            ask = theme::icon_button(ui, theme::Icon::Delete, "Delete this report (asks first)").clicked();
                            egui::Frame::NONE
                                .inner_margin(egui::Margin::symmetric(8, 6))
                                .show(ui, |ui| {
                                    // Title over metadata, wrapping in the
                                    // row's remaining width.
                                    ui.vertical(|ui| {
                                        ui.set_width(ui.available_width());
                                        ui.add(egui::Label::new(theme::prominent(&r.title).strong()).wrap());
                                        ui.label(theme::metadata(if current { format!("{} · open", r.preset.label()) } else { r.preset.label().to_string() }));
                                    });
                                })
                        })
                        .inner;
                    if ask {
                        self.confirm_report_delete = Some(r.slug.clone());
                    }
                    if self.confirm_report_delete.as_deref() == Some(r.slug.as_str()) {
                        match confirm_report_delete_ui(ui, &r.title, &r.slug) {
                            Some(true) => self.delete_report(root, &r.slug),
                            Some(false) => self.confirm_report_delete = None,
                            None => {}
                        }
                    }
                    let resp = ui.interact(row.response.rect, egui::Id::new(("craft-report-row", r.slug.as_str())), egui::Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_stroke(row.response.rect, 4.0, ui.visuals().widgets.hovered.bg_stroke, egui::StrokeKind::Inside);
                    }
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        open = Some(r.slug.clone());
                    }
                    ui.separator();
                }
            }
            if let Some(slug) = open {
                if self.open.as_deref() == Some(slug.as_str()) && self.report.is_some() {
                    // The report open behind the list: as it was left.
                    self.home = false;
                } else {
                    self.open_report(root, &slug);
                }
            }
        });
    }

    /// Peer Review, left: Give Peer Review. GUI drawing code (exempt).
    fn give_section(&mut self, ui: &mut egui::Ui, action: &mut Option<CraftAction>) {
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(16)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(theme::section_heading("Give Peer Review"));
            ui.label("Review another researcher's manuscript. Your comments stay in a folder you choose, outside the library; the manuscript opens in the reader and is never ingested.");
            ui.add_space(8.0);
            match &self.peer {
                Some(dir) => {
                    ui.label(theme::metadata(format!("Open: {}", dir.display())));
                    ui.label(theme::supporting("The review window is beside the reader."));
                    if ui.add(theme::button("Choose another folder…")).clicked() {
                        *action = Some(CraftAction::PickPeerFolder);
                    }
                }
                None => {
                    if ui.add(theme::primary_button(ui, "Give Peer Review…")).on_hover_text("Choose or create the folder for this review").clicked() {
                        *action = Some(CraftAction::PickPeerFolder);
                    }
                }
            }
        });
    }

    /// Peer Review, right: Respond to Peer Review. GUI drawing code (exempt).
    fn respond_section(&mut self, ui: &mut egui::Ui, root: Option<&KovanRoot>, action: &mut Option<CraftAction>) {
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(16)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(theme::section_heading("Respond to Peer Review"));
            ui.label("Organise reviewers' comments on your own report and prepare your responses: stage 5 of the report.");
            ui.add_space(8.0);
            let Some(root) = root else {
                ui.label(theme::supporting("Open a library (Consolidate Knowledge → Open library) to see your reports."));
                return;
            };
            let reports = store::list(root);
            if reports.is_empty() {
                ui.label(theme::supporting("No reports yet: create one under Home."));
            }
            let mut respond = None;
            for r in &reports {
                ui.horizontal_wrapped(|ui| {
                    if ui.add(theme::button(format!("Respond: {}", r.title))).clicked() {
                        respond = Some(r.slug.clone());
                    }
                    ui.label(theme::metadata(r.preset.label()));
                });
            }
            if let Some(slug) = respond {
                if self.open.as_deref() != Some(slug.as_str()) || self.report.is_none() {
                    self.open_report(root, &slug);
                }
                self.home = false;
                self.stage = Stage::Respond;
                *action = Some(CraftAction::ShowReport);
            }
        });
    }

    fn report_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, index: Option<&KnowledgeIndex>, action: &mut Option<CraftAction>) {
        let Some(r) = self.report.clone() else { return };
        ui.horizontal_wrapped(|ui| {
            if ui.add(theme::button("All Reports")).on_hover_text("The report stays open: Continue on the All Reports page brings you back").clicked() {
                self.go_home();
            }
            self.title_ui(ui, root, &r);
            ui.label(theme::metadata(r.preset().label()));
            let tip = "Undo cannot take back a step that changed the concept map";
            if ui.add_enabled(self.history.can_undo(), theme::button("Undo")).on_hover_text(tip).clicked() {
                self.step_history(root, false);
            }
            if ui.add_enabled(self.history.can_redo(), theme::button("Redo")).clicked() {
                self.step_history(root, true);
            }
            if ui.add(theme::button("Export guide")).on_hover_text("The Research Narrative Guide (#2113): your scaffold as Markdown, to keep beside LaTeX, Word or PowerPoint").clicked() {
                self.export(ui.ctx(), root, "guide.md", &report::guide(&r));
            }
        });
        if !self.editing() {
            return;
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for s in Stage::ALL {
                let text = egui::RichText::new(s.label()).size(theme::type_scale::STAGE_TAB);
                let text = if self.stage == s { text.strong() } else { text };
                ui.selectable_value(&mut self.stage, s, text);
            }
        });
        ui.separator();
        match self.stage {
            Stage::Dump => self.dump_ui(ui, root, &r, action),
            Stage::Narrative => self.narrative_ui(ui, root, &r),
            Stage::Literature | Stage::Results => self.evidence_ui(ui, root, index, &r, action),
            Stage::Framing => self.framing_ui(ui, root, &r),
            Stage::Respond => self.respond_ui(ui, root, &r, action),
        }
    }

    fn export(&mut self, ctx: &egui::Context, root: &KovanRoot, name: &str, text: &str) {
        let Some(slug) = self.open.clone() else { return };
        let path = store::report_dir(root, &slug).join("exports").join(name);
        ctx.copy_text(text.to_string());
        self.message = match store::write_export(&path, text) {
            Ok(()) => format!("Wrote {} (also copied to the clipboard).", path.display()),
            Err(e) => e.to_string(),
        };
    }

    /// Export Bibliography (#2132): builds the report's cited references
    /// as BibTeX and asks where to save them. The save dialog opens in the
    /// folder last saved to, else the report's own folder, with
    /// `<report>.bib` suggested; [`Self::save_bibliography`] writes it.
    /// Reads the report and the library, writes nothing until a file is
    /// chosen.
    fn export_bibliography(&mut self, root: &KovanRoot, r: &Report, action: &mut Option<CraftAction>) {
        let Some(slug) = self.open.clone() else { return };
        let bib = match store::bibliography(root, r) {
            Ok(b) => b,
            Err(e) => {
                self.message = e.to_string();
                return;
            }
        };
        if bib.cited == 0 {
            self.message = "This report cites no papers or artifacts yet.".into();
            return;
        }
        let dir = match self.bibliography_dir.clone() {
            Some(d) if d.is_dir() => d,
            _ => store::report_dir(root, &slug),
        };
        self.pending_bibliography = Some(bib);
        *action = Some(CraftAction::SaveBibliography { dir, file_name: format!("{slug}.bib") });
    }

    /// Write the bibliography [`Self::export_bibliography`] built to `path`,
    /// the file the save dialog chose; keys the library lacks are named in
    /// the message. Nothing is written without a pending bibliography.
    pub(super) fn save_bibliography(&mut self, path: &std::path::Path) {
        let Some(bib) = self.pending_bibliography.take() else { return };
        self.message = match store::write_export(path, &bib.bibtex) {
            Ok(()) => {
                self.bibliography_dir = path.parent().map(std::path::Path::to_path_buf);
                let mut m = format!("Saved {} reference(s) to {}.", bib.cited - bib.unresolved.len(), path.display());
                if !bib.unresolved.is_empty() {
                    m = format!(
                        "{m} {} of {} cited references are not in the library's bibliography: {}.",
                        bib.unresolved.len(), bib.cited, bib.unresolved.join(", ")
                    );
                }
                m
            }
            Err(e) => e.to_string(),
        };
    }

    // ---------------------------------------------------------- stage 1

    fn dump_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report, action: &mut Option<CraftAction>) {
        // Writing an equation stays on Dump Results (maintainer,
        // 2026-12-21: "Even when in the derive equation mode, i should
        // still be in the dump result").
        if self.equation.is_some() {
            self.equation_ui(ui, root);
            return;
        }
        // Side by side when there is room, else the list above the
        // preview (#2136: at phone width the columns overflowed).
        if ui.available_width() >= DUMP_COLUMNS_MIN {
            ui.columns(2, |cols| {
                self.dataset_list(&mut cols[0], root, r, action);
                self.dataset_preview(&mut cols[1], root, r, action);
            });
        } else {
            self.dataset_list(ui, root, r, action);
            ui.separator();
            self.dataset_preview(ui, root, r, action);
        }
    }

    /// Dump Results' datasets: the import button and the list, each row
    /// `[Delete] [name] … [Manage connections]`: Delete asks first
    /// (2026-12-17); Manage connections opens the panel under the row that
    /// links the dataset to Results & Discussion nodes and subnodes
    /// (2026-12-21).
    fn dataset_list(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report, action: &mut Option<CraftAction>) {
        ui.strong("Datasets");
        ui.weak("CSV and PNG files are the authoritative data, kept unchanged in the report; previews only say how to look at them. Equations you write are saved beside them as .tex files. Drop files here, or:");
        if ui.add(theme::button("Import CSV or PNG…")).clicked() {
            *action = Some(CraftAction::PickResult);
        }
        if ui
            .add(theme::button("Write equation"))
            .on_hover_text("Derive in LaTeX with a live preview; saved in the report as a .tex file that compiles on its own")
            .clicked()
        {
            let n = r.of_role(Role::Dataset).iter().filter(|d| d.fields.file.as_deref().map(report::is_equation_file).unwrap_or(false)).count();
            self.equation = Some(EquationDraft::new(None, format!("Equation {}", n + 1), ""));
        }
        for d in r.of_role(Role::Dataset) {
            let chosen = self.dataset.as_deref() == Some(d.id.as_str());
            let managing = self.manage_connections.as_deref() == Some(d.id.as_str());
            let (mut delete, mut select, mut manage) = (false, false, false);
            egui::Sides::new().shrink_left().wrap().show(
                ui,
                |ui| {
                    delete = theme::icon_button(ui, theme::Icon::Delete, "Delete this dataset (asks first)").clicked();
                    select = ui.add(egui::Button::selectable(chosen, &d.heading).wrap()).clicked();
                },
                |ui| {
                    manage = ui
                        .add(theme::button("Manage connections").selected(managing))
                        .on_hover_text("Link this dataset to, or unlink it from, the Results & Discussion nodes and subnodes")
                        .clicked();
                },
            );
            if delete {
                self.confirm_dataset_delete = Some(d.id.clone());
            }
            if select {
                self.dataset = Some(d.id.clone());
                self.preview = None;
                self.csv = None;
                self.image = None;
            }
            if manage {
                self.manage_connections = if managing { None } else { Some(d.id.clone()) };
            }
            if self.manage_connections.as_deref() == Some(d.id.as_str()) {
                self.connections_ui(ui, root, r, d);
            }
            if self.confirm_dataset_delete.as_deref() == Some(d.id.as_str()) {
                match self.confirm_dataset_delete_ui(ui, &d.heading) {
                    Some(true) => self.delete_dataset(root, &d.id),
                    Some(false) => self.confirm_dataset_delete = None,
                    None => {}
                }
            }
        }
    }

    /// The Manage connections panel under dataset `d`'s row: every Results
    /// & Discussion node and subnode, in storyline order, with a checkbox
    /// that links `d` to it (as `supports`, the default evidence kind) or
    /// unlinks it, and the kind of each link it holds.
    ///
    /// GUI drawing code, exempt from the reaching-test rule; the edits it
    /// makes are tested through [`Self::set_dataset_connection`].
    fn connections_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report, d: &Item) {
        let target = format!("#{}", d.id);
        let mut change: Option<(String, Option<RelationKind>)> = None;
        let mut close = false;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.add(egui::Label::new(theme::prominent(format!("Connections of \"{}\"", d.heading))).wrap());
            let nodes = results_nodes(r);
            if nodes.is_empty() {
                ui.add(
                    egui::Label::new(theme::supporting(
                        "Results & Discussion has no nodes yet: add them in 2a. Craft Narrative, then link this dataset here.",
                    ))
                    .wrap(),
                );
            } else {
                ui.add(egui::Label::new(theme::supporting("Tick a node to link this dataset to it; untick to remove the link (the dataset stays).")).wrap());
            }
            for (n, depth) in nodes {
                let held = n.links.iter().find(|(t, _)| *t == target).map(|(_, k)| *k);
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(depth as f32 * theme::type_scale::ICON_TARGET);
                    let mut on = held.is_some();
                    let name = if n.heading.trim().is_empty() { "(untitled node)" } else { n.heading.as_str() };
                    if ui.add(egui::Checkbox::new(&mut on, name)).changed() {
                        change = Some((n.id.clone(), on.then_some(RelationKind::Supports)));
                    }
                    if let Some(kind) = held {
                        egui::ComboBox::from_id_salt(("craft-dump-conn", d.id.as_str(), n.id.as_str())).selected_text(kind.label()).show_ui(ui, |ui| {
                            for k in EVIDENCE_KINDS {
                                if ui.selectable_label(kind == k, k.label()).clicked() && k != kind {
                                    change = Some((n.id.clone(), Some(k)));
                                }
                            }
                        });
                    }
                });
            }
            close = ui.add(theme::button("Done")).clicked();
        });
        if let Some((node, kind)) = change {
            self.set_dataset_connection(root, &node, &d.id, kind);
        }
        if close {
            self.manage_connections = None;
        }
    }

    /// Link dataset `dataset` to node `node` with `kind`, or remove that
    /// link when `kind` is `None`, through `ReportCommand::Link` /
    /// `Unlink` (so Undo takes it back).
    fn set_dataset_connection(&mut self, root: &KovanRoot, node: &str, dataset: &str, kind: Option<RelationKind>) {
        let target = format!("#{dataset}");
        let command = match kind {
            Some(kind) => ReportCommand::Link { doc: self.doc(), from: node.to_string(), target, kind, now: now() },
            None => ReportCommand::Unlink { doc: self.doc(), from: node.to_string(), target, now: now() },
        };
        self.run(root, command);
    }

    /// Delete report `slug` with its folder ([`store::delete_report`]), after
    /// its confirmation; when it is the open report, close it, so nothing
    /// on screen points at files that are gone.
    pub(super) fn delete_report(&mut self, root: &KovanRoot, slug: &str) {
        self.confirm_report_delete = None;
        match store::delete_report(root, slug) {
            Ok(_) => {
                self.message.clear();
                if self.open.as_deref() == Some(slug) {
                    self.open = None;
                    self.report = None;
                    self.buffers.clear();
                    self.selected = None;
                    self.dataset = None;
                    self.preview = None;
                    self.csv = None;
                    self.image = None;
                    self.ingest_claim = None;
                    self.confirm_save = false;
                    self.confirm_dataset_delete = None;
                    self.manage_connections = None;
                    self.history.clear();
                    self.home = true;
                }
            }
            Err(e) => self.message = format!("could not delete the report: {e}"),
        }
    }

    /// The confirmation under a dataset's row: `Some(true)` for Delete,
    /// `Some(false)` for Cancel, `None` while it waits (KOVAN UI rule 5).
    ///
    /// GUI drawing code, exempt from the reaching-test rule; the delete it
    /// leads to is tested through [`Self::delete_dataset`].
    fn confirm_dataset_delete_ui(&mut self, ui: &mut egui::Ui, heading: &str) -> Option<bool> {
        let mut answer = None;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.add(egui::Label::new(theme::prominent(format!("Delete the dataset \"{heading}\"?"))).wrap());
            ui.add(
                egui::Label::new(theme::supporting(
                    "It leaves this report, every claim's link to it goes, and its file is deleted from the report's data folder.",
                ))
                .wrap(),
            );
            ui.add(
                egui::Label::new(
                    theme::supporting("Undo cannot restore it: this clears the report's Undo history.")
                        .color(ui.visuals().warn_fg_color)
                        .strong(),
                )
                .wrap(),
            );
            ui.horizontal(|ui| {
                if ui.add(theme::button("Cancel")).clicked() {
                    answer = Some(false);
                }
                if ui.add(theme::button("Delete")).clicked() {
                    answer = Some(true);
                }
            });
        });
        answer
    }

    /// The selected `.tex` dataset, typeset, with **Edit equation**, which
    /// opens it in the equation editor.
    ///
    /// GUI drawing code, exempt from the reaching-test rule; reached by
    /// `write_equation_saves_a_tex_dataset_and_goes_back`.
    fn equation_preview_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, id: &str, heading: &str, file: &str) {
        if self.csv.as_ref().map(|(i, _)| i != id).unwrap_or(true) {
            let slug = self.open.clone().unwrap_or_default();
            let body = match store::read_equation_body(root, &slug, file) {
                Ok(b) => b,
                Err(e) => format!("% {e}"),
            };
            self.csv = Some((id.to_string(), body));
        }
        let body = self.csv.as_ref().map(|(_, t)| t.clone()).unwrap_or_default();
        if ui.add(theme::button("Edit equation")).on_hover_text("Open this equation in the editor, with its live preview").clicked() {
            self.equation = Some(EquationDraft::new(Some(id.to_string()), heading.to_string(), &body));
            return;
        }
        egui::ScrollArea::vertical().id_salt("craft-equation-dataset").show(ui, |ui| {
            self.tex_preview.ui(ui, &body);
        });
        ui.weak(format!("data: {file}"));
    }

    /// The equation editor (maintainer, 2026-12-21): **Save and go back**
    /// at the top left, the equation's name beside it, then Kvim on the
    /// left and the live preview on the right (one above the other when
    /// narrow). `:w` saves, `:wq` saves and goes back, `:q!` goes back
    /// without saving.
    ///
    /// GUI drawing code, exempt from the reaching-test rule; what it does
    /// is tested through [`Self::save_equation`] and the headless test
    /// `write_equation_saves_a_tex_dataset_and_goes_back`.
    fn equation_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot) {
        let Some(mut draft) = self.equation.take() else { return };
        let mut back = false;
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            if ui.add(theme::primary_button(ui, "Save and go back")).on_hover_text("Save the equation and return to the datasets").clicked() {
                save = true;
                back = true;
            }
            ui.label(theme::prominent("Name"));
            ui.add(egui::TextEdit::singleline(&mut draft.name).hint_text("equation name").desired_width(260.0));
            if draft.kvim.is_modified() {
                ui.label(theme::metadata("unsaved"));
            }
        });
        ui.add(egui::Label::new(theme::supporting(
            r"LaTeX as it goes inside \begin{document}: prose, $…$ inline, $$…$$ or \[…\] displayed. Saved as a .tex file in the report's data folder that compiles with pdflatex on its own.",
        )).wrap());
        if !draft.note.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(&draft.note).color(ui.visuals().warn_fg_color)).wrap());
        }
        ui.separator();
        let signal = if ui.available_width() >= DUMP_COLUMNS_MIN {
            let mut signal = None;
            ui.columns(2, |cols| {
                signal = draft.kvim.ui(&mut cols[0], None);
                equation_preview_column(&mut cols[1], &mut draft);
            });
            signal
        } else {
            let h = (ui.available_height() * 0.5).max(240.0);
            let signal = ui.allocate_ui(egui::vec2(ui.available_width(), h), |ui| draft.kvim.ui(ui, None)).inner;
            ui.separator();
            equation_preview_column(ui, &mut draft);
            signal
        };
        match signal {
            Some(EditorSignal::Write) => save = true,
            Some(EditorSignal::WriteThenQuit) => {
                save = true;
                back = true;
            }
            Some(EditorSignal::Quit) => {
                self.dataset = draft.id.clone();
                self.csv = None;
                return;
            }
            Some(EditorSignal::QuitUnsaved) => {
                draft.note = "Unsaved changes: Save and go back keeps them, :q! leaves without saving.".to_string();
            }
            None => {}
        }
        if save && !self.save_equation(root, &mut draft) {
            back = false;
        }
        if back {
            self.dataset = draft.id.clone();
            self.csv = None;
        } else {
            self.equation = Some(draft);
        }
    }

    /// Save `draft`: a new equation is added as a `.tex` dataset under a
    /// free name ([`store::plan_new_equation`]); an existing one has its
    /// file rewritten and its name kept in step. False, with the reason in
    /// the draft's note, when the write failed.
    fn save_equation(&mut self, root: &KovanRoot, draft: &mut EquationDraft) -> bool {
        let Some(slug) = self.open.clone() else { return false };
        let body = draft.kvim.text();
        let name = if draft.name.trim().is_empty() { "Equation".to_string() } else { draft.name.trim().to_string() };
        match draft.id.clone() {
            None => match self.run(root, store::plan_new_equation(root, &slug, &name, &body, &now())) {
                Some(id) => draft.id = Some(id),
                None => {
                    draft.note = format!("Not saved: {}", self.message);
                    return false;
                }
            },
            Some(id) => {
                self.run(root, ReportCommand::EditEquation { doc: self.doc(), id: id.clone(), body, now: now() });
                if !self.message.is_empty() {
                    draft.note = format!("Not saved: {}", self.message);
                    return false;
                }
                let held = self.report.as_ref().and_then(|r| r.get(&id)).map(|i| i.heading.clone());
                if held.as_deref() != Some(name.as_str()) {
                    self.run(root, ReportCommand::EditNode { doc: self.doc(), id, heading: Some(name), body: None, stance: None, now: now() });
                }
            }
        }
        draft.note.clear();
        draft.kvim.mark_saved();
        true
    }

    /// Delete dataset `id` from the open report with its file
    /// ([`store::delete_dataset`]: the item, every link to it and the file
    /// in `data/`, in one write), clear its preview if it was showing, and
    /// clear Undo, which cannot bring the file back (maintainer,
    /// 2026-12-17: "Delete should remove the file on disk"; "Warn about
    /// the undo being unable to restore").
    fn delete_dataset(&mut self, root: &KovanRoot, id: &str) {
        self.confirm_dataset_delete = None;
        if self.manage_connections.as_deref() == Some(id) {
            self.manage_connections = None;
        }
        let slug = self.open.clone().unwrap_or_default();
        match store::delete_dataset(root, &slug, id) {
            Ok(()) => {
                self.message.clear();
                self.history.clear();
                if self.dataset.as_deref() == Some(id) {
                    self.dataset = None;
                    self.preview = None;
                    self.csv = None;
                    self.image = None;
                }
            }
            Err(e) => self.message = format!("could not delete the dataset: {e}"),
        }
        self.reload(root);
    }

    /// Dump Results' preview of the selected dataset: a PNG as it is, a
    /// CSV as a graph or a table.
    fn dataset_preview(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report, action: &mut Option<CraftAction>) {
        let Some(id) = self.dataset.clone() else {
            ui.weak("Select a dataset to preview it.");
            return;
        };
        let Some(item) = r.get(&id) else { return };
        let file = item.fields.file.clone().unwrap_or_default();
        if report::is_equation_file(&file) {
            self.graph_rect = None;
            self.equation_preview_ui(ui, root, &id, &item.heading, &file);
            return;
        }
        if store::ResultKind::of(Path::new(&file)) == Some(store::ResultKind::Png) {
            self.graph_rect = None;
            self.image_ui(ui, root, &id, &file);
            ui.weak(format!("data: {file}"));
            return;
        }
        if self.csv.as_ref().map(|(i, _)| i != &id).unwrap_or(true) {
            let slug = self.open.clone().unwrap_or_default();
            let text = store::read_dataset(root, &slug, &file).unwrap_or_else(|e| format!("# {e}"));
            self.csv = Some((id.clone(), text));
        }
        if self.preview.as_ref().map(|(i, _)| i != &id).unwrap_or(true) {
            self.preview = Some((id.clone(), item.fields.preview.clone().unwrap_or_default()));
        }
        let csv = self.csv.as_ref().map(|(_, t)| t.clone()).unwrap_or_default();
        let (header, rows) = report::csv_table(&csv);
        let mut save = false;
        if let Some((_, p)) = self.preview.as_mut() {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut p.mode, PreviewMode::Graph, "Graph");
                ui.selectable_value(&mut p.mode, PreviewMode::Table, "Table");
                egui::ComboBox::from_id_salt("craft-scale").selected_text(p.scale.label()).show_ui(ui, |ui| {
                    for s in Scale::ALL {
                        ui.selectable_value(&mut p.scale, s, s.label());
                    }
                });
                save = ui.button("Save preview").clicked();
                if p.mode == PreviewMode::Graph
                    && ui.button("Export graph as PNG…").on_hover_text("Save this graph as a PNG file; you choose where. The report is not changed.").clicked()
                {
                    let name = if p.title.trim().is_empty() { item.heading.clone() } else { p.title.clone() };
                    *action = Some(CraftAction::SaveGraph { file_name: format!("{}.png", report::slug(&name)) });
                }
            });
            if p.mode == PreviewMode::Graph {
                ui.horizontal_wrapped(|ui| {
                    // Hint text, so an empty field still shows where it
                    // is (#2136: they were invisible).
                    ui.label("Title");
                    ui.add(egui::TextEdit::singleline(&mut p.title).hint_text("graph title").desired_width(200.0));
                    ui.label("x label");
                    ui.add(egui::TextEdit::singleline(&mut p.x_label).hint_text("x axis").desired_width(140.0));
                    ui.label("y label");
                    ui.add(egui::TextEdit::singleline(&mut p.y_label).hint_text("y axis").desired_width(140.0));
                });
                if no_series_chosen(p) {
                    // #2136 (maintainer, 2026-12-17): a graph starts empty
                    // and the researcher picks what to plot.
                    ui.label(egui::RichText::new(ADD_SERIES_PROMPT).strong());
                }
                if p.series.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("x:");
                        for (c, name) in header.iter().enumerate() {
                            ui.radio_value(&mut p.x_column, c, name);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("series:");
                        for (c, name) in header.iter().enumerate() {
                            if c == p.x_column {
                                continue;
                            }
                            let mut on = p.y_columns.contains(&c);
                            if ui.checkbox(&mut on, name).changed() {
                                if on {
                                    p.y_columns.push(c);
                                } else {
                                    p.y_columns.retain(|&k| k != c);
                                }
                                p.y_columns.sort();
                                p.y_columns.dedup();
                            }
                        }
                    });
                } else {
                    series_editor(ui, &header, &mut p.series);
                }
                series_buttons(ui, &header, &rows, p);
                self.graph_rect = Some(plot(ui, &header, &rows, p));
            } else {
                self.graph_rect = None;
                table_ui(ui, &header, &rows, &id);
            }
        }
        if save {
            if let Some((_, p)) = self.preview.clone() {
                self.run(root, ReportCommand::SetPreview { doc: self.doc(), id: id.clone(), preview: p, now: now() });
            }
        }
        ui.weak(format!("data: {file}"));
    }

    /// Show a PNG result (#2136), decoded once per selection and scaled
    /// to the column's width, never above its own size.
    fn image_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, id: &str, file: &str) {
        if self.image.as_ref().map(|(i, _)| i != id).unwrap_or(true) {
            let slug = self.open.clone().unwrap_or_default();
            let loaded = match store::read_dataset_bytes(root, &slug, file) {
                Ok(bytes) => match decode_png(&bytes) {
                    Ok(img) => Ok(ui.ctx().load_texture(format!("craft-image-{id}"), img, egui::TextureOptions::LINEAR)),
                    Err(e) => Err(e),
                },
                Err(e) => Err(e.to_string()),
            };
            self.image = Some((id.to_string(), loaded));
        }
        match self.image.as_ref().map(|(_, t)| t) {
            Some(Ok(tex)) => {
                let size = tex.size_vec2();
                let scale = (ui.available_width() / size.x).min(1.0);
                egui::ScrollArea::vertical().id_salt(("craft-image", id)).max_height(600.0).show(ui, |ui| {
                    ui.add(egui::Image::new((tex.id(), size * scale)));
                });
                ui.label(theme::metadata(&format!("{} × {} px", size.x as u32, size.y as u32)));
            }
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            None => {}
        }
    }

    // ---------------------------------------------------------- stage 2a

    fn wizard_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report, section: Section) {
        let questions = report::wizard(r.preset(), section);
        if questions.is_empty() {
            return;
        }
        let needed: Vec<Section> = {
            let mut v: Vec<Section> = questions.iter().map(|q| q.section).collect();
            v.dedup();
            v
        };
        // A new report with none of its template nodes: add them all.
        if needed.iter().all(|s| r.roots(*s).is_empty()) {
            if ui.add(theme::button("Start the wizard (adds its nodes)")).clicked() {
                for s in needed {
                    self.run(root, ReportCommand::Scaffold { doc: self.doc(), section: s, now: now() });
                }
            }
            return;
        }
        // Template parent nodes missing from the storyline (deleted, or
        // dragged under another node): each can be added back, empty, in
        // its template place; drag subnodes into it yourself.
        let missing: Vec<(Section, u32, &'static str)> =
            needed.iter().flat_map(|s| r.missing_template_nodes(*s).into_iter().map(move |(k, t)| (*s, k, t))).collect();
        if !missing.is_empty() {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.label(theme::prominent("Template nodes not in the storyline"));
                ui.label(theme::supporting("Add one back as an empty parent node in its template place, then drag subnodes into it. Nothing else moves."));
                for (s, slot, title) in missing {
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(theme::button("Add this node")).clicked() {
                            self.run(root, ReportCommand::AddTemplateNode { doc: self.doc(), section: s, slot, now: now() });
                        }
                        ui.label(theme::prominent(title));
                        if s != section {
                            ui.label(theme::metadata(s.label()));
                        }
                    });
                }
            });
            ui.add_space(6.0);
        }
        for (k, q) in questions.iter().enumerate() {
            if r.wizard_node(q).is_some() {
                self.question_ui(ui, root, r, section, k, q);
            } else {
                ui.add(egui::Label::new(theme::prominent(format!("{}. {}", k + 1, q.text)).weak()).wrap());
                ui.label(theme::supporting("Its node is not in the storyline: add it above to answer here."));
                ui.add_space(6.0);
            }
        }
    }

    fn question_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report, section: Section, k: usize, q: &Question) {
        let Some(node) = r.wizard_node(q) else { return };
        ui.add(egui::Label::new(theme::prominent(format!("{}. {}", k + 1, q.text)).strong()).wrap());
        let answers: Vec<Item> = r.answers(q).into_iter().cloned().collect();
        for (n, a) in answers.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{}.", n + 1));
                self.heading_edit(ui, root, a, Place::Wizard);
                if theme::icon_button(ui, theme::Icon::Delete, "Delete this answer").clicked() {
                    self.run(root, ReportCommand::Delete { doc: self.doc(), id: a.id.clone() });
                }
            });
        }
        let key = format!("{section:?}-{k}");
        let mut add = false;
        ui.horizontal(|ui| {
            let buf = self.new_answer.entry(key.clone()).or_default();
            let resp = ui.add(egui::TextEdit::singleline(buf).hint_text("add an answer"));
            add = ui.add(theme::button("Add")).clicked() || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
        });
        if add {
            let text = self.new_answer.get(&key).cloned().unwrap_or_default();
            if !text.trim().is_empty() {
                self.run(root, ReportCommand::AddNode {
                    doc: self.doc(),
                    parent: Some(node.id.clone()),
                    section,
                    heading: text,
                    body: String::new(),
                    stance: q.stance,
                    now: now(),
                });
                self.new_answer.insert(key, String::new());
            }
        }
        ui.add_space(6.0);
    }

    /// A single-line edit of an item's heading, saved when it loses focus.
    /// An item's heading: wraps to as many lines as it needs within the
    /// width it has (never clipped sideways), and is saved when it loses
    /// focus or Enter is pressed (a heading holds no line breaks). A click
    /// puts the caret where it lands; nothing is selected for you. A node
    /// just added empty takes the keyboard focus.
    fn heading_edit(&mut self, ui: &mut egui::Ui, root: &KovanRoot, item: &Item, place: Place) {
        let stored = shown_heading(&item.heading);
        let buf = self.buffers.entry(item.id.clone()).or_insert_with(|| (stored.to_string(), item.body.clone()));
        let resp = ui.add(
            egui::TextEdit::multiline(&mut buf.0)
                .id(heading_id(&item.id, place))
                .font(egui::FontId::proportional(theme::type_scale::PROMINENT))
                .desired_rows(1)
                .hint_text("New point")
                .desired_width(ui.available_width().clamp(60.0, 320.0)),
        );
        if place != Place::Wizard && self.focus.as_deref() == Some(item.id.as_str()) {
            resp.request_focus();
            self.focus = None;
        }
        let entered = buf.0.contains('\n');
        if entered {
            buf.0 = buf.0.replace(['\r', '\n'], "");
            resp.surrender_focus();
        }
        if (resp.lost_focus() || entered) && buf.0 != stored {
            let h = buf.0.clone();
            self.run(root, ReportCommand::EditNode { doc: self.doc(), id: item.id.clone(), heading: Some(h), body: None, stance: None, now: now() });
            self.buffers.remove(&item.id);
        }
    }

    /// Go to 2b Literature Review with main node `id` selected (#2131):
    /// navigation only, by the node's stable id; nothing is written.
    fn review_literature_for(&mut self, id: &str) {
        self.stage = Stage::Literature;
        self.selected = Some(id.to_string());
    }

    /// The report's title, renamed in place (#2131): a click on it edits
    /// it, Enter or clicking away saves (`ReportCommand::Retitle`, the
    /// header's own title; the folder, id and contents never change),
    /// Escape cancels.
    fn title_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report) {
        let id = egui::Id::new("craft-report-retitle");
        let Some(buf) = self.retitle.as_mut() else {
            let label = egui::Label::new(theme::page_heading(r.title())).sense(egui::Sense::click());
            if ui.add(label).on_hover_text("Click to rename this report; its folder and contents stay as they are").clicked() {
                self.retitle = Some(r.title().to_string());
                ui.memory_mut(|m| m.request_focus(id));
            }
            return;
        };
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let resp = ui.add(
            egui::TextEdit::singleline(buf)
                .id(id)
                .font(egui::FontId::proportional(theme::type_scale::PAGE_HEADING))
                .desired_width(ui.available_width().clamp(200.0, 720.0)),
        );
        if escape {
            self.retitle = None;
            return;
        }
        if resp.lost_focus() {
            let title = buf.trim().to_string();
            self.retitle = None;
            if !title.is_empty() && title != r.title() {
                self.run(root, ReportCommand::Retitle { doc: self.doc(), title, now: now() });
            }
        }
    }

    /// A multi-line edit of an item's body, saved when it loses focus.
    fn body_edit(&mut self, ui: &mut egui::Ui, root: &KovanRoot, item: &Item, hint: &str, rows: usize) {
        let buf = self.buffers.entry(item.id.clone()).or_insert_with(|| (item.heading.clone(), item.body.clone()));
        let resp = ui.add(egui::TextEdit::multiline(&mut buf.1).desired_rows(rows).hint_text(hint).desired_width(f32::INFINITY));
        if resp.lost_focus() && buf.1 != item.body {
            let b = buf.1.clone();
            self.run(root, ReportCommand::EditNode { doc: self.doc(), id: item.id.clone(), heading: None, body: Some(b), stance: None, now: now() });
            self.buffers.remove(&item.id);
        }
    }

    fn narrative_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report) {
        let columns = Section::narrative_columns(r.preset());
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.headlines_only, "Headlines only")
                .on_hover_text("Only the main messages, in order: does the story come through without the detail? (#2116)");
            ui.weak("Write raw text; nothing is polished or generated for you. Drag ☰ onto a node to make it a subnode, or between nodes to reorder.");
        });
        if self.headlines_only {
            ui.weak("Prefer a headline that states a finding over one that names a topic.");
            for s in Section::storyline_rows(r.preset()) {
                if columns.len() > 1 {
                    storyline_fold(*s, columns.len()).show(ui, |ui| {
                        self.storyline_list(ui, root, r, *s);
                    });
                } else {
                    self.storyline_list(ui, root, r, *s);
                }
            }
            return;
        }
        // #2135: three wizards, Intro / lit review, Results and discussion,
        // Methods and methodology, side by side when they fit, else stacked
        // in the same order (maintainer: "Stack them"); then each storyline
        // as its own linear row, left to right, one row under another, in
        // the paper's order (maintainer, 2026-12-16: "Storyline is linear,
        // Left to right, 3 rows"; "And it is in paper order").
        let wide = columns.len() > 1 && ui.available_width() >= NARRATIVE_COLUMN_MIN * columns.len() as f32;
        if wide {
            ui.columns(columns.len(), |cols| {
                for (c, s) in cols.iter_mut().zip(columns.iter()) {
                    c.label(theme::section_heading(column_title(*s)));
                    c.label(theme::supporting(column_note(*s)));
                    self.section_wizard(c, root, r, *s);
                }
            });
        } else {
            for s in columns {
                if columns.len() > 1 {
                    ui.label(theme::section_heading(column_title(*s)));
                    ui.label(theme::supporting(column_note(*s)));
                }
                self.section_wizard(ui, root, r, *s);
            }
        }
        // Each row folds vertically (maintainer, 2026-12-21: "each needs
        // to be able to be vertically collapsed"); open by default.
        for s in Section::storyline_rows(r.preset()) {
            ui.separator();
            storyline_fold(*s, columns.len()).show(ui, |ui| {
                if egui::DragAndDrop::has_payload_of_type::<NodeDrag>(ui.ctx()) {
                    ui.weak("Drop on a node to make a subnode, between nodes to place it, or anywhere else here to make it the last main node.");
                }
                self.storyline_row(ui, root, r, *s);
            });
        }
    }

    /// `section`'s wizard, folding. Its area is registered under a fixed
    /// id, `("craft-wizard-area", label)`, so where it sits can be read
    /// back headlessly (the #2135 layout test).
    fn section_wizard(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report, section: Section) {
        let area = ui
            .vertical(|ui| {
                egui::CollapsingHeader::new(theme::section_heading(match section {
                    Section::Narrative => "Narrative wizard",
                    _ => "Wizard",
                }))
                .id_salt(("craft-narrative-wizard", section.label()))
                .default_open(true)
                .show(ui, |ui| {
                    self.wizard_ui(ui, root, r, section);
                });
            })
            .response
            .rect;
        let _ = ui.interact(area, egui::Id::new(("craft-wizard-area", section.label())), egui::Sense::hover());
    }

    /// `section`'s storyline: its main nodes as one linear row of cards,
    /// left to right, scrolling sideways.
    fn storyline_row(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report, section: Section) {
        let roots: Vec<Item> = r.roots(section).into_iter().cloned().collect();
        let count = roots.len();
        let out = egui::ScrollArea::horizontal()
            .id_salt(("craft-storyline", section.label()))
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    for (pos, n) in roots.iter().enumerate() {
                        self.drop_gap(ui, root, &roots, pos, section);
                        self.card_ui(ui, root, r, n, pos, count);
                    }
                    self.drop_gap(ui, root, &roots, count, section);
                    if ui.button("+ main node").clicked() {
                        self.run(root, ReportCommand::AddNode {
                            doc: self.doc(), parent: None, section, heading: String::new(),
                            body: String::new(), stance: None, now: now(),
                        });
                    }
                });
            });
        // The row's own height, not the page below it: three rows' drop
        // areas must not overlap, or a drop lands in the wrong storyline.
        let area = egui::Rect::from_min_size(out.inner_rect.min, egui::vec2(out.inner_rect.width(), out.content_size.y));
        // Dropped anywhere else in the storyline: the last main node.
        let rest = ui.interact(area, egui::Id::new(("craft-storyline-drop", section.label())), egui::Sense::hover());
        if let Some(p) = rest.dnd_release_payload::<NodeDrag>() {
            egui::DragAndDrop::clear_payload(ui.ctx());
            let from = roots.iter().position(|n| n.id == p.0);
            self.move_node(root, &p.0, None, section, drop_index(from, count));
        }
    }

    /// One main node's card: its controls, heading, supporting message,
    /// hints and subnodes. `pos` of `count` main nodes in its storyline.
    fn card_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report, n: &Item, pos: usize, count: usize) {
        let section = n.fields.section.unwrap_or_default();
        let frame = egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(320.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    drag_handle(ui, &n.id);
                    if pos > 0 && theme::icon_button(ui, theme::Icon::MoveLeft, "Move this main node one place earlier").clicked() {
                        self.move_node(root, &n.id, None, section, pos - 1);
                    }
                    if pos + 1 < count && theme::icon_button(ui, theme::Icon::MoveRight, "Move this main node one place later").clicked() {
                        self.move_node(root, &n.id, None, section, pos + 1);
                    }
                    if theme::icon_button(ui, theme::Icon::Delete, "Delete this main node with its subnodes").clicked() {
                        self.run(root, ReportCommand::Delete { doc: self.doc(), id: n.id.clone() });
                    }
                    let review = egui::Button::new("Literature")
                        .min_size(egui::vec2(0.0, theme::type_scale::ICON_TARGET));
                    if ui.add(review).on_hover_text("Review literature for this storyline node (opens 2b with it selected)").clicked() {
                        self.review_literature_for(&n.id);
                    }
                });
                self.heading_edit(ui, root, n, Place::Card);
                self.body_edit(ui, root, n, "why it matters (supporting message)", 2);
                hints_ui(ui, r, &n.id);
                self.subtree_ui(ui, root, r, n, 0);
            });
        });
        self.drop_on_node(root, r, &frame.response, &n.id);
    }

    /// The main nodes of `section` as an ordered, editable list.
    fn storyline_list(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report, section: Section) {
        let roots: Vec<Item> = r.roots(section).into_iter().cloned().collect();
        let count = roots.len();
        for (pos, n) in roots.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("{}.", pos + 1));
                if pos > 0 && theme::icon_button(ui, theme::Icon::MoveUp, "Move this node one place earlier").clicked() {
                    self.move_node(root, &n.id, None, section, pos - 1);
                }
                if pos + 1 < count && theme::icon_button(ui, theme::Icon::MoveDown, "Move this node one place later").clicked() {
                    self.move_node(root, &n.id, None, section, pos + 1);
                }
                self.heading_edit(ui, root, n, Place::List);
            });
        }
    }

    /// A gap between main nodes of `section` that a dragged node can be
    /// dropped into.
    fn drop_gap(&mut self, ui: &mut egui::Ui, root: &KovanRoot, roots: &[Item], slot: usize, section: Section) {
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(10.0, 160.0), egui::Sense::hover());
        if resp.dnd_hover_payload::<NodeDrag>().is_some() {
            ui.painter().rect_filled(rect.shrink2(egui::vec2(3.0, 0.0)), 2.0, ui.visuals().selection.bg_fill);
        }
        if let Some(p) = resp.dnd_release_payload::<NodeDrag>() {
            egui::DragAndDrop::clear_payload(ui.ctx());
            let from = roots.iter().position(|n| n.id == p.0);
            self.move_node(root, &p.0, None, section, drop_index(from, slot));
        }
    }

    /// A node dropped on node `target` becomes its last child.
    fn drop_on_node(&mut self, root: &KovanRoot, r: &Report, resp: &egui::Response, target: &str) {
        if let Some(p) = resp.dnd_release_payload::<NodeDrag>() {
            // One drop, one move: a row's drop is not also its box's.
            egui::DragAndDrop::clear_payload(&resp.ctx);
            if p.0 != target {
                let index = r.children(target).len();
                self.move_node(root, &p.0, Some(target.to_string()), Section::Narrative, index);
            }
        }
    }

    fn move_node(&mut self, root: &KovanRoot, id: &str, parent: Option<String>, section: Section, index: usize) {
        self.run(root, ReportCommand::MoveNode { doc: self.doc(), id: id.to_string(), parent, section, index, now: now() });
    }

    fn subtree_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report, parent: &Item, depth: usize) {
        let children: Vec<Item> = r.children(&parent.id).into_iter().cloned().collect();
        let count = children.len();
        for (pos, c) in children.iter().enumerate() {
            // The heading on its own line, beside its grip; the controls on
            // the line under it, so neither squeezes the other in a card.
            let indent = 12.0 * (depth + 1) as f32;
            let row = ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.add_space(indent);
                    drag_handle(ui, &c.id);
                    let mark = match c.fields.stance {
                        Some(Stance::Supporting) => "(+)",
                        Some(Stance::Refuting) => "(−)",
                        None => "•",
                    };
                    ui.label(mark);
                    self.heading_edit(ui, root, c, Place::Card);
                });
                ui.horizontal(|ui| {
                    ui.add_space(indent + theme::type_scale::ICON_TARGET);
                    if pos > 0 && theme::icon_button(ui, theme::Icon::MoveUp, "Move this subnode one place earlier").clicked() {
                        self.move_node(root, &c.id, Some(parent.id.clone()), Section::Narrative, pos - 1);
                    }
                    if pos + 1 < count && theme::icon_button(ui, theme::Icon::MoveDown, "Move this subnode one place later").clicked() {
                        self.move_node(root, &c.id, Some(parent.id.clone()), Section::Narrative, pos + 1);
                    }
                    if theme::icon_button(ui, theme::Icon::Add, "Add a subnode under this one").clicked() {
                        self.run(root, ReportCommand::AddNode {
                            doc: self.doc(), parent: Some(c.id.clone()), section: Section::Narrative, heading: String::new(),
                            body: String::new(), stance: None, now: now(),
                        });
                    }
                    if theme::icon_button(ui, theme::Icon::Delete, "Delete this subnode with its subnodes").clicked() {
                        self.run(root, ReportCommand::Delete { doc: self.doc(), id: c.id.clone() });
                    }
                });
            });
            self.drop_on_node(root, r, &row.response, &c.id);
            self.subtree_ui(ui, root, r, c, depth + 1);
        }
        if depth == 0
            && ui.add(egui::Button::new("+ subnode").min_size(egui::vec2(0.0, theme::type_scale::ICON_TARGET))).on_hover_text("Add a subnode under this main node").clicked()
        {
            self.run(root, ReportCommand::AddNode {
                doc: self.doc(), parent: Some(parent.id.clone()), section: Section::Narrative, heading: String::new(),
                body: String::new(), stance: None, now: now(),
            });
        }
    }

    // ---------------------------------------------------- stages 2b and 3

    fn evidence_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, index: Option<&KnowledgeIndex>, r: &Report, action: &mut Option<CraftAction>) {
        let results = self.stage == Stage::Results;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Ingest Literature…").on_hover_text("The paper you ingest is linked to the selected claim as related_to").clicked() {
                if let (Some(slug), Some(claim)) = (self.open.clone(), self.selected.clone()) {
                    self.ingest_claim = Some((slug, claim));
                }
                *action = Some(CraftAction::Ingest);
            }
            if !results {
                if r.header.fields.saved == Some(true) {
                    if ui.button("Go to KOVAN Concept Map").clicked() {
                        let path = self.open.as_deref().map(store::concept_root).unwrap_or_default();
                        *action = Some(CraftAction::GoToConcept(path));
                    }
                } else if ui.button("Save to Concept Map").on_hover_text("Store every storyline node as a concept on the map, with its evidence").clicked() {
                    self.confirm_save = true;
                }
            }
            if results {
                ui.weak("Link your own results (stage 1 datasets) and literature to the claims. Results stay tentative until scrutinised.");
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(theme::button("Export Bibliography")).on_hover_text("Save the BibTeX of every paper and artifact this report cites, each once, from the library's bibliography; you choose where (#2132)").clicked() {
                    self.export_bibliography(root, r, action);
                }
            });
        });
        if self.confirm_save {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.strong("Save to Concept Map");
                ui.label("Every storyline node becomes a concept under reports/ on the KOVAN Concept Map, and its evidence becomes relations. This operation cannot be undone.");
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        self.confirm_save = false;
                        self.save_to_map(root);
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm_save = false;
                    }
                });
            });
        }
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.strong("Narrative");
            egui::ScrollArea::vertical().id_salt("craft-ev-tree").show(ui, |ui| {
                for n in r.items.iter().filter(|i| i.fields.role == Role::Node && Section::narrative_columns(r.preset()).contains(&i.fields.section.unwrap_or_default())) {
                    let sup = n.links.iter().filter(|(_, k)| supports(*k)).count();
                    let con = n.links.iter().filter(|(_, k)| *k == RelationKind::Contradicts).count();
                    let chosen = self.selected.as_deref() == Some(n.id.as_str());
                    let label = format!("{}{} (+{sup} −{con})", "  ".repeat(usize::from(n.level.saturating_sub(2))), n.heading);
                    let resp = ui.selectable_label(chosen, label).on_hover_text("Drop evidence here to move it to this claim");
                    if resp.clicked() {
                        self.selected = Some(n.id.clone());
                    }
                    if let Some(p) = resp.dnd_release_payload::<LinkDrag>() {
                        if p.0 != n.id {
                            self.run(root, ReportCommand::MoveLink { doc: self.doc(), from: p.0.clone(), to: n.id.clone(), target: p.1.clone(), now: now() });
                        }
                    }
                }
            });
            let ui = &mut cols[1];
            let Some(sel) = self.selected.clone().and_then(|s| r.get(&s).cloned()) else {
                ui.weak("Select a claim on the left.");
                return;
            };
            egui::ScrollArea::vertical().id_salt("craft-ev-bubble").show(ui, |ui| {
                self.bubble_ui(ui, root, index, r, &sel, results, action);
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn bubble_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, index: Option<&KnowledgeIndex>, r: &Report, sel: &Item, results: bool, action: &mut Option<CraftAction>) {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            self.heading_edit(ui, root, sel, Place::Claim);
            self.body_edit(ui, root, sel, "the claim in more words", 2);
            for (title, pick) in [("Supporting", 0u8), ("Contradicting", 1), ("Related", 2)] {
                let links: Vec<(String, RelationKind)> = sel
                    .links
                    .iter()
                    .filter(|(_, k)| match pick {
                        0 => supports(*k),
                        1 => *k == RelationKind::Contradicts,
                        _ => !supports(*k) && *k != RelationKind::Contradicts,
                    })
                    .cloned()
                    .collect();
                ui.strong(format!("{title} ({})", links.len()));
                for (t, k) in links {
                    self.link_row(ui, root, r, sel, &t, k, action);
                }
            }
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("+ supporting subnode").clicked() {
                    self.add_sub(root, &sel.id, Some(Stance::Supporting));
                }
                if ui.small_button("+ refuting subnode").clicked() {
                    self.add_sub(root, &sel.id, Some(Stance::Refuting));
                }
            });
            self.concepts_ui(ui, root, index, r, sel, action);
        });
        ui.separator();
        ui.strong("Link evidence to this claim");
        ui.horizontal_wrapped(|ui| {
            let kind = self.evidence_kind.unwrap_or(RelationKind::Supports);
            egui::ComboBox::from_id_salt("craft-ev-kind").selected_text(kind.label()).show_ui(ui, |ui| {
                for k in EVIDENCE_KINDS {
                    if ui.selectable_label(kind == k, k.label()).clicked() {
                        self.evidence_kind = Some(k);
                    }
                }
            });
            ui.add(egui::TextEdit::singleline(&mut self.evidence_query).hint_text("search papers and artifacts"));
        });
        let kind = self.evidence_kind.unwrap_or(RelationKind::Supports);
        let mut link = None;
        if results {
            for d in r.of_role(Role::Dataset) {
                if ui.button(format!("result: {}", d.heading)).clicked() {
                    link = Some(format!("#{}", d.id));
                }
            }
        }
        if let Some(index) = index {
            let stale = self.candidates.as_ref().map(|(q, _)| q != &self.evidence_query).unwrap_or(true);
            if stale {
                let found = library_candidates(root, index, &self.evidence_query, &[CandidateKind::Paper, CandidateKind::Artifact]);
                self.candidates = Some((self.evidence_query.clone(), found));
            }
            if let Some((_, found)) = &self.candidates {
                for c in found.iter().take(30) {
                    if ui.button(format!("{} — {}", c.candidate.label, c.candidate.detail)).clicked() {
                        link = Some(c.node.clone());
                    }
                }
            }
        } else {
            ui.weak("The library index is not loaded yet.");
        }
        if let Some(target) = link {
            self.run(root, ReportCommand::Link { doc: self.doc(), from: sel.id.clone(), target, kind, now: now() });
        }
    }

    /// The claim's concepts (#2109, #2112): the one it is stored as, the
    /// existing ones it refers to, hints, and a search to link more.
    #[allow(clippy::too_many_arguments)]
    fn concepts_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, index: Option<&KnowledgeIndex>, r: &Report, sel: &Item, action: &mut Option<CraftAction>) {
        ui.separator();
        ui.strong("Concepts");
        hints_ui(ui, r, &sel.id);
        match &sel.fields.concept {
            Some(c) => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Stored as {}", concept_path(c)));
                    if ui.small_button("Go to KOVAN Concept Map").clicked() {
                        *action = Some(CraftAction::GoToConcept(concept_path(c).to_string()));
                    }
                });
            }
            None => {
                if sel.fields.section.unwrap_or_default() == Section::Narrative
                    && ui.small_button("Store Concept").on_hover_text("Store this node as a concept on the map, to reuse it in other reports. Cannot be undone.").clicked()
                {
                    self.store_one(root, &sel.id);
                }
            }
        }
        for c in sel.fields.concepts.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("refers to {}", concept_path(&c)));
                if ui.small_button("go").clicked() {
                    *action = Some(CraftAction::GoToConcept(concept_path(&c).to_string()));
                }
                if theme::icon_button(ui, theme::Icon::Remove, "Unlink this concept from the node (the concept stays on the map)").clicked() {
                    self.run(root, ReportCommand::UnlinkConcept { doc: self.doc(), id: sel.id.clone(), concept: c.clone(), now: now() });
                }
            });
        }
        let mut reminder = sel.fields.reminder == Some(true);
        if ui.checkbox(&mut reminder, "Explained again on purpose (a reminder)").changed() {
            self.run(root, ReportCommand::SetReminder { doc: self.doc(), id: sel.id.clone(), reminder, now: now() });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Link to Existing Concept Map");
            ui.add(egui::TextEdit::singleline(&mut self.concept_query).hint_text("search concepts").desired_width(180.0));
        });
        let Some(index) = index else { return };
        if self.concept_query.trim().is_empty() {
            return;
        }
        let q = self.concept_query.to_lowercase();
        let mut pick = None;
        for c in index.collections.iter().filter(|c| c.path.to_lowercase().contains(&q) || c.name.to_lowercase().contains(&q)).take(20) {
            let node = crate::graph::collection_node(&c.path);
            if sel.fields.concepts.contains(&node) || sel.fields.concept.as_ref() == Some(&node) {
                continue;
            }
            if ui.small_button(format!("{} — {}", c.name, c.path)).clicked() {
                pick = Some(node);
            }
        }
        if let Some(concept) = pick {
            self.run(root, ReportCommand::LinkConcept { doc: self.doc(), id: sel.id.clone(), concept, now: now() });
        }
    }

    fn add_sub(&mut self, root: &KovanRoot, parent: &str, stance: Option<Stance>) {
        let heading = match stance {
            Some(Stance::Refuting) => "Counterargument",
            Some(Stance::Supporting) | None => "Supporting point",
        };
        self.run(root, ReportCommand::AddNode {
            doc: self.doc(), parent: Some(parent.to_string()), section: Section::Narrative, heading: heading.into(),
            body: String::new(), stance, now: now(),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn link_row(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report, sel: &Item, target: &str, kind: RelationKind, action: &mut Option<CraftAction>) {
        ui.horizontal_wrapped(|ui| {
            let id = egui::Id::new(("craft-link-drag", sel.id.as_str(), target));
            ui.dnd_drag_source(id, LinkDrag(sel.id.clone(), target.to_string()), |ui| {
                theme::grip(ui, "Drag onto another claim on the left to move this evidence there");
            });
            let label = match target.strip_prefix('#').and_then(|id| r.get(id)) {
                Some(i) => format!("result: {}", i.heading),
                None => target.to_string(),
            };
            if ui.link(label).on_hover_text("Open the source").clicked() {
                match evidence_opens(target) {
                    Some((citekey, artifact)) => *action = Some(CraftAction::OpenEvidence { citekey, artifact }),
                    None => {
                        if let Some(id) = target.strip_prefix('#') {
                            self.dataset = Some(id.to_string());
                            self.stage = Stage::Dump;
                        }
                    }
                }
            }
            egui::ComboBox::from_id_salt(format!("craft-k-{}-{target}", sel.id)).selected_text(kind.label()).show_ui(ui, |ui| {
                for k in EVIDENCE_KINDS {
                    if ui.selectable_label(kind == k, k.label()).clicked() && k != kind {
                        self.run(root, ReportCommand::Link { doc: self.doc(), from: sel.id.clone(), target: target.to_string(), kind: k, now: now() });
                    }
                }
            });
            egui::ComboBox::from_id_salt(format!("craft-m-{}-{target}", sel.id)).selected_text("move to…").show_ui(ui, |ui| {
                for n in r.ranked_nodes(None) {
                    if n.id != sel.id && ui.selectable_label(false, &n.heading).clicked() {
                        self.run(root, ReportCommand::MoveLink { doc: self.doc(), from: sel.id.clone(), to: n.id.clone(), target: target.to_string(), now: now() });
                    }
                }
            });
            if theme::icon_button(ui, theme::Icon::Remove, "Remove this evidence from the claim (the evidence itself stays)").clicked() {
                self.run(root, ReportCommand::Unlink { doc: self.doc(), from: sel.id.clone(), target: target.to_string(), now: now() });
            }
        });
    }

    // ---------------------------------------------------------- stage 4

    fn framing_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report) {
        ui.horizontal(|ui| {
            for s in [Section::Introduction, Section::Conclusion, Section::Abstract] {
                ui.selectable_value(&mut self.framing, s, s.label());
            }
        });
        if !matches!(self.framing, Section::Introduction | Section::Conclusion | Section::Abstract) {
            self.framing = Section::Introduction;
        }
        match self.framing {
            Section::Abstract => self.abstract_ui(ui, root, r),
            s => {
                self.wizard_ui(ui, root, r, s);
                if !r.roots(s).is_empty() {
                    ui.separator();
                    ui.strong("Order");
                    self.storyline_list(ui, root, r, s);
                }
            }
        }
    }

    fn abstract_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report) {
        let abs = r.roots(Section::Abstract).first().map(|i| (*i).clone());
        let Some(abs) = abs else {
            if ui.button("Start the abstract").clicked() {
                self.run(root, ReportCommand::Scaffold { doc: self.doc(), section: Section::Abstract, now: now() });
            }
            return;
        };
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.strong("Outline");
            egui::ScrollArea::vertical().id_salt("craft-outline").show(ui, |ui| {
                for s in [Section::Introduction, Section::Narrative, Section::ResultsDiscussion, Section::Methods, Section::Conclusion] {
                    for n in r.roots(s) {
                        egui::CollapsingHeader::new(&n.heading).id_salt(format!("craft-o-{}", n.id)).show(ui, |ui| {
                            if !n.body.is_empty() {
                                ui.label(&n.body);
                            }
                            for c in r.children(&n.id) {
                                ui.label(format!("• {}", c.heading));
                            }
                            for (t, k) in &n.links {
                                ui.weak(format!("{}: {t}", k.label()));
                            }
                        });
                    }
                }
            });
            let ui = &mut cols[1];
            ui.strong("Abstract / executive summary");
            self.body_edit(ui, root, &abs, "write it last, from the outline", 14);
        });
    }

    // ---------------------------------------------------------- stage 5

    fn respond_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report, action: &mut Option<CraftAction>) {
        ui.weak("Reviewer comments and manuscripts are confidential: nothing here is sent anywhere.");
        ui.horizontal_wrapped(|ui| {
            ui.label("Round");
            ui.add(egui::DragValue::new(&mut self.review_round).range(1..=20));
            ui.label("Reviewer");
            ui.add(egui::TextEdit::singleline(&mut self.reviewer).desired_width(80.0));
            if ui.button("Keep reviewer document…").on_hover_text("Copied unchanged into the report's review folder").clicked() {
                *action = Some(CraftAction::PickReviewerDocument);
            }
            if ui.button("Archive Before Revision").clicked() {
                if let Some(slug) = self.open.clone() {
                    self.message = match store::archive(root, &slug, &today()) {
                        Ok(name) => format!("Archived as {name}."),
                        Err(e) => e.to_string(),
                    };
                }
            }
            if ui.button("Export point-by-point").clicked() {
                self.export(ui.ctx(), root, "response-to-reviewers.md", &report::point_by_point(r));
            }
        });
        if let Some(slug) = &self.open {
            let archives = store::archives(root, slug);
            if !archives.is_empty() {
                ui.weak(format!("Archives: {}", archives.join(", ")));
            }
        }
        egui::CollapsingHeader::new("Add comments").default_open(r.of_role(Role::ReviewComment).is_empty()).show(ui, |ui| {
            ui.add(egui::TextEdit::multiline(&mut self.paste).desired_rows(5).hint_text("paste the reviewer's comments; a blank line separates them").desired_width(f32::INFINITY));
            if ui.button("Split into comments").clicked() {
                self.split = store::split_comments(&self.paste);
            }
            let mut remove = None;
            for (n, c) in self.split.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(format!("{}.", n + 1));
                    ui.add(egui::TextEdit::multiline(c).desired_rows(2).desired_width(500.0));
                    if theme::icon_button(ui, theme::Icon::Remove, "Remove this piece").clicked() {
                        remove = Some(n);
                    }
                });
            }
            if let Some(n) = remove {
                self.split.remove(n);
            }
            if !self.split.is_empty() && ui.button(format!("Add {} comments", self.split.len())).clicked() {
                for text in std::mem::take(&mut self.split) {
                    self.run(root, ReportCommand::AddComment { doc: self.doc(), round: self.review_round.max(1), reviewer: self.reviewer.clone(), text, now: now() });
                }
                self.paste.clear();
            }
        });
        egui::ScrollArea::vertical().id_salt("craft-comments").show(ui, |ui| {
            for c in r.of_role(Role::ReviewComment).into_iter().cloned().collect::<Vec<Item>>() {
                self.comment_ui(ui, root, r, &c);
            }
            ui.separator();
            self.tasks_ui(ui, root, r);
        });
    }

    fn comment_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report, c: &Item) {
        egui::CollapsingHeader::new(&c.heading).id_salt(format!("craft-c-{}", c.id)).show(ui, |ui| {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.label(egui::RichText::new(&c.body).italics());
            });
            let t = self.triage.entry(c.id.clone()).or_insert_with(|| c.fields.triage.clone().unwrap_or_default());
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt(format!("craft-a-{}", c.id))
                    .selected_text(t.assessment.map(|a| a.label()).unwrap_or("assessment…"))
                    .show_ui(ui, |ui| {
                        for a in Assessment::ALL {
                            ui.selectable_value(&mut t.assessment, Some(a), a.label());
                        }
                    });
                egui::ComboBox::from_id_salt(format!("craft-r-{}", c.id))
                    .selected_text(t.response.map(|a| a.label()).unwrap_or("response…"))
                    .show_ui(ui, |ui| {
                        for a in ResponseKind::ALL {
                            ui.selectable_value(&mut t.response, Some(a), a.label());
                        }
                    });
                for w in Work::ALL {
                    let mut on = t.work.contains(&w);
                    if ui.checkbox(&mut on, w.label()).changed() {
                        if on {
                            t.work.push(w);
                        } else {
                            t.work.retain(|x| *x != w);
                        }
                    }
                }
                ui.label("effort");
                ui.add(egui::TextEdit::singleline(&mut t.effort).desired_width(80.0));
            });
            let t = t.clone();
            if Some(&t) != c.fields.triage.as_ref() && ui.button("Save triage").clicked() {
                self.run(root, ReportCommand::TriageComment { doc: self.doc(), id: c.id.clone(), triage: t, now: now() });
            }
            let buf = self.buffers.entry(c.id.clone()).or_insert_with(|| (c.fields.response.clone(), c.fields.changes.clone()));
            ui.label("Your response");
            let r1 = ui.add(egui::TextEdit::multiline(&mut buf.0).desired_rows(2).desired_width(f32::INFINITY));
            ui.label("Changes to the manuscript");
            let r2 = ui.add(egui::TextEdit::multiline(&mut buf.1).desired_rows(2).desired_width(f32::INFINITY));
            if (r1.lost_focus() || r2.lost_focus()) && (buf.0 != c.fields.response || buf.1 != c.fields.changes) {
                let (response, changes) = buf.clone();
                self.run(root, ReportCommand::Respond { doc: self.doc(), id: c.id.clone(), response, changes, now: now() });
                self.buffers.remove(&c.id);
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("Affects:");
                for (t, _) in &c.links {
                    let name = t.strip_prefix('#').and_then(|id| r.get(id)).map(|i| i.heading.clone()).unwrap_or_else(|| t.clone());
                    if ui.small_button(format!("{name} \u{00D7}")).on_hover_text("Unlink this node from the comment").clicked() {
                        self.run(root, ReportCommand::Unlink { doc: self.doc(), from: c.id.clone(), target: t.clone(), now: now() });
                    }
                }
                egui::ComboBox::from_id_salt(format!("craft-af-{}", c.id)).selected_text("+ node").show_ui(ui, |ui| {
                    for n in r.ranked_nodes(None) {
                        if ui.selectable_label(false, &n.heading).clicked() {
                            self.run(root, ReportCommand::Link { doc: self.doc(), from: c.id.clone(), target: format!("#{}", n.id), kind: RelationKind::RelatedTo, now: now() });
                        }
                    }
                });
            });
        });
    }

    fn tasks_ui(&mut self, ui: &mut egui::Ui, root: &KovanRoot, r: &Report) {
        ui.strong("Revision tasks");
        for t in r.of_role(Role::RevisionTask) {
            let mut done = t.fields.done == Some(true);
            ui.horizontal_wrapped(|ui| {
                if ui.checkbox(&mut done, &t.heading).changed() {
                    let (id, d) = (t.id.clone(), done);
                    self.run(root, ReportCommand::SetTaskDone { doc: self.doc(), id, done: d, now: now() });
                }
                let names: Vec<String> = t
                    .links
                    .iter()
                    .filter_map(|(x, _)| x.strip_prefix('#').and_then(|id| r.get(id)).map(|i| i.heading.clone()))
                    .collect();
                ui.weak(names.join(", "));
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.task_text).hint_text("new task"));
            for c in r.of_role(Role::ReviewComment) {
                let mut on = self.task_comments.contains(&c.id);
                if ui.checkbox(&mut on, &c.heading).changed() {
                    if on {
                        self.task_comments.push(c.id.clone());
                    } else {
                        self.task_comments.retain(|x| *x != c.id);
                    }
                }
            }
            if ui.button("Add task").clicked() && !self.task_text.trim().is_empty() {
                let (text, comments) = (std::mem::take(&mut self.task_text), std::mem::take(&mut self.task_comments));
                self.run(root, ReportCommand::AddTask { doc: self.doc(), text, comments, now: now() });
            }
        });
    }

    // ---------------------------------------------------- Give Peer Review

    /// The Give Peer Review window (#2118), over whatever page is showing,
    /// so the manuscript stays readable in the PDF reader beside it.
    /// `pdf_page` is the reader's current page, 1-based.
    ///
    /// GUI drawing code, exempt from the reaching-test rule; reached by the
    /// headless test below.
    pub(super) fn peer_window(&mut self, ctx: &egui::Context, pdf_page: u32) -> Option<CraftAction> {
        let dir = self.peer.clone()?;
        let mut action = None;
        let mut open = true;
        egui::Window::new("Give Peer Review").open(&mut open).default_width(420.0).show(ctx, |ui| {
            ui.weak(format!("Confidential. Kept in {} only; never ingested or sent anywhere.", dir.display()));
            if ui.button("Open manuscript PDF…").clicked() {
                action = Some(CraftAction::PickManuscript);
            }
            ui.separator();
            if self.peer_step == 0 {
                if self.peer_page == 0 {
                    self.peer_page = pdf_page.max(1);
                }
                ui.strong("Step 1: where");
                ui.horizontal(|ui| {
                    ui.label("PDF page");
                    ui.add(egui::DragValue::new(&mut self.peer_page).range(1..=100_000));
                    if ui.small_button("current").clicked() {
                        self.peer_page = pdf_page.max(1);
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Manuscript page");
                    ui.add(egui::TextEdit::singleline(&mut self.peer_mpage).desired_width(60.0));
                    ui.label("line");
                    ui.add(egui::TextEdit::singleline(&mut self.peer_mline).desired_width(60.0));
                });
                if ui.button("Next").clicked() {
                    self.peer_step = 1;
                }
            } else {
                ui.strong("Step 2: comment");
                ui.add(egui::TextEdit::multiline(&mut self.peer_text).desired_rows(4).desired_width(f32::INFINITY));
                ui.horizontal(|ui| {
                    if ui.button("Back").clicked() {
                        self.peer_step = 0;
                    }
                    if ui.button("Add comment").clicked() && !self.peer_text.trim().is_empty() {
                        let command = ReportCommand::AddReviewNote {
                            doc: DocKey::File(PEER_REVIEW_DOC.to_string()),
                            pdf_page: self.peer_page,
                            manuscript_page: std::mem::take(&mut self.peer_mpage),
                            manuscript_line: std::mem::take(&mut self.peer_mline),
                            text: std::mem::take(&mut self.peer_text),
                            now: now(),
                        };
                        if let Err(e) = store::apply_in_folder(&dir, command) {
                            self.message = e.to_string();
                        }
                        self.peer_step = 0;
                        self.peer_page = 0;
                        self.reload_peer();
                    }
                });
            }
            ui.separator();
            if let Some(r) = self.peer_report.clone() {
                egui::ScrollArea::vertical().max_height(240.0).id_salt("craft-peer").show(ui, |ui| {
                    for (n, note) in r.of_role(Role::ReviewNote).into_iter().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(format!("{}.", n + 1));
                            ui.weak(format!("p.{} l.{}", note.fields.manuscript_page, note.fields.manuscript_line));
                            ui.label(&note.body);
                            if theme::icon_button(ui, theme::Icon::Delete, "Delete this review note").clicked() {
                                let command = ReportCommand::Delete { doc: DocKey::File(PEER_REVIEW_DOC.to_string()), id: note.id.clone() };
                                if let Err(e) = store::apply_in_folder(&dir, command) {
                                    self.message = e.to_string();
                                }
                            }
                        });
                    }
                });
                if ui.button("Export numbered comments").clicked() {
                    let text = report::numbered_review(&r);
                    ctx.copy_text(text.clone());
                    let path = dir.join("review-comments.txt");
                    self.message = match store::write_export(&path, &text) {
                        Ok(()) => format!("Wrote {} (also copied).", path.display()),
                        Err(e) => e.to_string(),
                    };
                }
                self.reload_peer_if_changed(&r);
            }
            if !self.message.is_empty() {
                ui.weak(&self.message);
            }
        });
        if !open {
            self.peer = None;
            self.peer_report = None;
        }
        action
    }

    fn reload_peer_if_changed(&mut self, shown: &Report) {
        if let Some(dir) = &self.peer {
            if let Ok(now) = store::load_peer_review(dir) {
                if &now != shown {
                    self.peer_report = Some(now);
                }
            }
        }
    }
}

/// A heading as the editor shows it: kovan-core stores an empty heading
/// as "(untitled)" so the file parses; the researcher sees an empty box
/// with its hint instead, and types straight in.
fn shown_heading(heading: &str) -> &str {
    if heading == "(untitled)" {
        ""
    } else {
        heading
    }
}

/// Where a heading's edit box is drawn. A node's heading can be on screen
/// twice (a wizard answer is also a storyline subnode), and each box needs
/// its own id, or one keystroke lands in both.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Place {
    /// A wizard question's answer list.
    Wizard,
    /// A storyline card, main node or subnode.
    Card,
    /// The headlines-only list.
    List,
    /// The evidence page's claim heading.
    Claim,
}

/// The text edit id of item `id`'s heading in `place`: stable, so a click
/// keeps its caret and a new node can be focused.
fn heading_id(id: &str, place: Place) -> egui::Id {
    egui::Id::new(("craft-heading", id, place))
}

/// The ☰ handle that drags node `id` (#2107).
///
/// GUI drawing code, exempt from the reaching-test rule; reached by the
/// headless test below.
fn drag_handle(ui: &mut egui::Ui, id: &str) {
    ui.dnd_drag_source(egui::Id::new(("craft-node-drag", id)), NodeDrag(id.to_string()), |ui| {
        theme::grip(ui, "Drag onto a node to make this its subnode, or between main nodes to reorder");
    });
}

/// The #2112 hints for node `id`, drawn small and weak: suggestions, never
/// blocking.
///
/// GUI drawing code, exempt from the reaching-test rule; reached by the
/// headless test below.
fn hints_ui(ui: &mut egui::Ui, r: &Report, id: &str) {
    for h in report::hints(r, id) {
        let heading = |first: &str| r.get(first).map(|i| i.heading.clone()).unwrap_or_default();
        let text = match h {
            report::Hint::IntroducedIn { concept, first } => {
                format!("{} was introduced earlier, in \"{}\"", concept_path(&concept), heading(&first))
            }
            report::Hint::PossiblyRedundant { concept, first } => format!(
                "possibly explains {} again (as \"{}\" does); mark it a reminder if that is on purpose",
                concept_path(&concept),
                heading(&first)
            ),
        };
        ui.weak(egui::RichText::new(text).small().italics());
    }
}

/// What a store did, for the status line.
fn saved_message(st: &store::Stored) -> String {
    let mut m = format!("Stored {} concepts and {} relations on the concept map.", st.concepts.len(), st.relations);
    if !st.failed.is_empty() {
        m.push_str(&format!(" Not linked: {}", st.failed.join("; ")));
    }
    m
}

/// Every Results & Discussion node of `r` and its subnodes, depth first in
/// storyline order, each with its depth below the main node (0 for a main
/// node).
fn results_nodes(r: &Report) -> Vec<(&Item, usize)> {
    let mut out = Vec::new();
    let mut stack: Vec<(&Item, usize)> = r.roots(Section::ResultsDiscussion).into_iter().rev().map(|n| (n, 0)).collect();
    while let Some((n, depth)) = stack.pop() {
        out.push((n, depth));
        for c in r.children(&n.id).into_iter().rev() {
            stack.push((c, depth + 1));
        }
    }
    out
}

fn supports(k: RelationKind) -> bool {
    matches!(k, RelationKind::Supports | RelationKind::Validates | RelationKind::VerifiedAgainst)
}

/// The value of `cell` on a `log` axis, or as is.
fn axis(v: f64, log: bool) -> Option<f64> {
    if !v.is_finite() {
        return None;
    }
    if log {
        if v > 0.0 {
            Some(v.r_log10())
        } else {
            None
        }
    } else {
        Some(v)
    }
}

/// The confirmation under a report's row on All Reports: `Some(true)` for
/// Delete, `Some(false)` for Cancel, `None` while it waits (KOVAN UI rule
/// 5). It names the folder that goes and says Undo cannot restore it.
///
/// GUI drawing code, exempt from the reaching-test rule; the delete it
/// confirms is `store::delete_report`, tested.
fn confirm_report_delete_ui(ui: &mut egui::Ui, title: &str, slug: &str) -> Option<bool> {
    let mut answer = None;
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.add(egui::Label::new(theme::prominent(format!("Delete the report \"{title}\"?"))).wrap());
        ui.add(
            egui::Label::new(theme::supporting(format!(
                "Its folder reports/{slug}/ is deleted: the report, its datasets in data/, reviewer documents and archived versions. Concepts already saved to the concept map stay."
            )))
            .wrap(),
        );
        ui.add(
            egui::Label::new(
                theme::supporting("Undo cannot restore it. A version you committed stays in the library's Git history.")
                    .color(ui.visuals().warn_fg_color)
                    .strong(),
            )
            .wrap(),
        );
        ui.horizontal(|ui| {
            if ui.add(theme::button("Cancel")).clicked() {
                answer = Some(false);
            }
            if ui.add(theme::button("Delete")).clicked() {
                answer = Some(true);
            }
        });
    });
    answer
}

/// What the graph shows before the researcher has chosen a series (#2136).
pub(super) const ADD_SERIES_PROMPT: &str = "Add a series to begin plotting.";

/// Whether the researcher has chosen nothing to plot yet: no series and no
/// y columns. A new dataset starts so (#2136, maintainer 2026-12-17: "Begin
/// with no automatically generated series"); before that, no y columns
/// meant every column but x, which drew unrelated variables on one axis.
pub(super) fn no_series_chosen(p: &Preview) -> bool {
    p.series.is_empty() && p.y_columns.is_empty()
}

/// The series of a preview: per y column, its name and (x, y) points on
/// the preview's axes (a point a log axis cannot show is left out). Since
/// #2136 a preview with its own series plots those instead, and one with
/// neither plots nothing ([`no_series_chosen`]).
pub(super) fn series(header: &[String], rows: &[Vec<String>], p: &Preview) -> Vec<(String, Vec<(f64, f64)>)> {
    let (lx, ly) = p.scale.logs();
    if !p.series.is_empty() {
        return p
            .series
            .iter()
            .map(|s| {
                let name = if s.name.trim().is_empty() { header.get(s.y_column).cloned().unwrap_or_default() } else { s.name.clone() };
                let pts = s.points(rows).into_iter().filter_map(|(x, y)| Some((axis(x, lx)?, axis(y, ly)?))).collect();
                (name, pts)
            })
            .collect();
    }
    p.y_columns
        .iter()
        .copied()
        .filter(|&c| c < header.len())
        .map(|c| {
            let pts = rows
                .iter()
                .filter_map(|row| {
                    let x = row.get(p.x_column).and_then(|s| report::csv_number(s))?;
                    let y = row.get(c).and_then(|s| report::csv_number(s))?;
                    Some((axis(x, lx)?, axis(y, ly)?))
                })
                .collect();
            (header[c].clone(), pts)
        })
        .collect()
}

/// The series a preview without its own shows, written out (#2136): one
/// per chosen y column against the x column, so adding a series keeps
/// them; none when nothing is chosen yet.
fn explicit_series(header: &[String], p: &Preview) -> Vec<report::Series> {
    p.y_columns
        .iter()
        .copied()
        .filter(|&c| c < header.len())
        .map(|c| report::Series { name: header[c].clone(), x_column: p.x_column, y_column: c, ..report::Series::default() })
        .collect()
}

/// A new series after `list` (#2136): the next pair of columns after the
/// last series' (`t1,T1,t2,T2`), or the first two columns when they run
/// out.
fn next_series(header: &[String], list: &[report::Series]) -> report::Series {
    let (x, y) = match list.last() {
        Some(s) if s.x_column.max(s.y_column) + 2 < header.len() => (s.x_column + 2, s.y_column + 2),
        _ => (0, 1.min(header.len().saturating_sub(1))),
    };
    report::Series { name: header.get(y).cloned().unwrap_or_default(), x_column: x, y_column: y, ..report::Series::default() }
}

/// The y column the split buttons use when there are no series yet: the
/// first chosen y column, else the first column that is not x (#2136).
fn split_y_column(header: &[String], p: &Preview) -> usize {
    match p.y_columns.first() {
        Some(&c) => c,
        None => (0..header.len()).find(|&c| c != p.x_column).unwrap_or(0),
    }
}

/// The buttons that make series (#2136): add one (paired columns), split
/// at x restarts (stacked runs), split by a label column (a long table),
/// and back to plain columns.
///
/// GUI drawing code, exempt from the reaching-test rule; what each button
/// makes is [`explicit_series`], [`next_series`],
/// `report::series_by_restart` and `report::series_by_group`, tested.
fn series_buttons(ui: &mut egui::Ui, header: &[String], rows: &[Vec<String>], p: &mut Preview) {
    let (x, y) = match p.series.first() {
        Some(s) => (s.x_column, s.y_column),
        None => (p.x_column, split_y_column(header, p)),
    };
    ui.horizontal_wrapped(|ui| {
        if ui.button("+ Add series").on_hover_text("A series with its own x and y columns and rows, as in a spreadsheet chart").clicked() {
            if p.series.is_empty() {
                p.series = explicit_series(header, p);
            }
            let next = next_series(header, &p.series);
            p.series.push(next);
        }
        if ui.button("Split where x restarts").on_hover_text("One series per run stacked in these columns: a new run starts where x falls back").clicked() {
            p.series = report::series_by_restart(header, rows, x, y);
        }
        // A menu button, not a combo box: it wraps like the buttons beside
        // it (a combo box widened the column at 150 %).
        ui.menu_button("Split by column…", |ui| {
            for (c, name) in header.iter().enumerate() {
                if ui.button(name).on_hover_text("One series per value in this column").clicked() {
                    p.series = report::series_by_group(rows, x, y, c);
                    ui.close();
                }
            }
        });
        if !p.series.is_empty() && ui.button("Plain columns").on_hover_text("Drop the series and plot columns against one x column again").clicked() {
            p.series.clear();
        }
    });
}

/// Edit each series (#2136): its name, x and y columns, rows (0: from the
/// first, to the last) and an optional label column and value.
///
/// GUI drawing code, exempt from the reaching-test rule; the series it
/// edits are plotted through `report::Series::points`, tested.
fn series_editor(ui: &mut egui::Ui, header: &[String], list: &mut Vec<report::Series>) {
    let column = |c: usize| header.get(c).cloned().unwrap_or_else(|| format!("column {}", c + 1));
    let mut remove = None;
    for (k, s) in list.iter_mut().enumerate() {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut s.name).hint_text("series name").desired_width(180.0));
                if theme::icon_button(ui, theme::Icon::Delete, "Remove this series").clicked() {
                    remove = Some(k);
                }
            });
            // Combo boxes do not wrap: x and y get a line of their own.
            ui.horizontal_wrapped(|ui| {
                ui.label("x");
                egui::ComboBox::from_id_salt(("craft-series-x", k)).selected_text(column(s.x_column)).show_ui(ui, |ui| {
                    for (c, name) in header.iter().enumerate() {
                        ui.selectable_value(&mut s.x_column, c, name);
                    }
                });
                ui.label("y");
                egui::ComboBox::from_id_salt(("craft-series-y", k)).selected_text(column(s.y_column)).show_ui(ui, |ui| {
                    for (c, name) in header.iter().enumerate() {
                        ui.selectable_value(&mut s.y_column, c, name);
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("rows");
                let mut first = s.first_row.unwrap_or(0);
                let mut last = s.last_row.unwrap_or(0);
                ui.add(egui::DragValue::new(&mut first).range(0..=usize::MAX).custom_formatter(|v, _| if v == 0.0 { "first".into() } else { format!("{v}") }));
                ui.label("to");
                ui.add(egui::DragValue::new(&mut last).range(0..=usize::MAX).custom_formatter(|v, _| if v == 0.0 { "last".into() } else { format!("{v}") }));
                s.first_row = (first > 0).then_some(first);
                s.last_row = (last > 0).then_some(last);
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("where");
                let shown = match s.group_column {
                    Some(c) => column(c),
                    None => "any column".into(),
                };
                egui::ComboBox::from_id_salt(("craft-series-group", k)).selected_text(shown).show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.group_column, None, "any column");
                    for (c, name) in header.iter().enumerate() {
                        ui.selectable_value(&mut s.group_column, Some(c), name);
                    }
                });
                if s.group_column.is_some() {
                    ui.label("is");
                    let mut v = s.group_value.clone().unwrap_or_default();
                    ui.add(egui::TextEdit::singleline(&mut v).hint_text("value").desired_width(100.0));
                    s.group_value = Some(v);
                } else {
                    s.group_value = None;
                }
            });
        });
    }
    if let Some(k) = remove {
        list.remove(k);
    }
}

/// An axis end's label (#2136): a log axis as `1e<v>`; otherwise four
/// significant figures, in exponent form when very large or small, so the
/// label fits beside the plot.
fn tick(v: f64, log: bool) -> String {
    if log {
        return format!("1e{v:.1}");
    }
    let a = v.abs();
    if a != 0.0 && !(1e-3..1e5).contains(&a) {
        return format!("{v:.3e}");
    }
    let decimals = if a == 0.0 { 0 } else { (3 - a.r_log10().floor() as i32).max(0) as usize };
    let s = format!("{v:.decimals$}");
    match s.contains('.') {
        true => s.trim_end_matches('0').trim_end_matches('.').to_string(),
        false => s,
    }
}

/// Decode a PNG result for display (#2136).
fn decode_png(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    match image::load_from_memory_with_format(bytes, image::ImageFormat::Png) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            Ok(egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
        }
        Err(e) => Err(format!("cannot show this PNG: {e}")),
    }
}

/// The part of `shot` under `rect` (points, at `ppp` pixels per point),
/// encoded as a PNG: the graph export (#2136).
fn graph_png(shot: &egui::ColorImage, rect: egui::Rect, ppp: f32) -> Result<Vec<u8>, String> {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(shot.size[0] as f32, shot.size[1] as f32) / ppp);
    if !screen.contains_rect(rect) {
        return Err("Scroll until the whole graph is on screen, then export it again.".into());
    }
    let part = shot.region(&rect, Some(ppp));
    let [w, h] = part.size;
    if w == 0 || h == 0 {
        return Err("the graph was not on screen".into());
    }
    let raw: Vec<u8> = part.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
    let Some(img) = image::RgbaImage::from_raw(w as u32, h as u32, raw) else {
        return Err("the screenshot had the wrong size".into());
    };
    let mut out = std::io::Cursor::new(Vec::new());
    match img.write_to(&mut out, image::ImageFormat::Png) {
        Ok(()) => Ok(out.into_inner()),
        Err(e) => Err(format!("cannot encode the PNG: {e}")),
    }
}

/// The CSV as a table (#2136): its header and cells as parsed, nothing
/// changed, in a grid that scrolls both ways; at most `TABLE_ROWS` rows.
///
/// GUI drawing code, exempt from the reaching-test rule; the parse it
/// shows is `report::csv_table`, tested in kovan-core.
fn table_ui(ui: &mut egui::Ui, header: &[String], rows: &[Vec<String>], id: &str) {
    const TABLE_ROWS: usize = 500;
    egui::ScrollArea::both().id_salt(("craft-table", id)).max_height(500.0).show(ui, |ui| {
        egui::Grid::new(("craft-table-grid", id)).striped(true).show(ui, |ui| {
            for h in header {
                ui.strong(h);
            }
            ui.end_row();
            for row in rows.iter().take(TABLE_ROWS) {
                for c in 0..header.len().max(row.len()) {
                    ui.label(row.get(c).map(String::as_str).unwrap_or(""));
                }
                ui.end_row();
            }
        });
    });
    if rows.len() > TABLE_ROWS {
        ui.label(theme::metadata(&format!("Showing {TABLE_ROWS} of {} rows; the file holds them all.", rows.len())));
    }
}

/// Draw the preview graph: every series as a line with its points, the
/// axes labelled, a legend. No fitting or transformation (#2106).
///
/// GUI drawing code, exempt from the reaching-test rule; [`series`] holds
/// its logic and is tested.
fn plot(ui: &mut egui::Ui, header: &[String], rows: &[Vec<String>], p: &Preview) -> egui::Rect {
    use egui::{pos2, Color32, Stroke};
    let data = series(header, rows, p);
    let size = egui::vec2(ui.available_width().max(200.0), 300.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0, Color32::GRAY), egui::StrokeKind::Inside);
    let all: Vec<(f64, f64)> = data.iter().flat_map(|(_, s)| s.iter().copied()).collect();
    if all.is_empty() {
        let text = if no_series_chosen(p) { ADD_SERIES_PROMPT } else { "no numeric data to plot" };
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::default(), Color32::GRAY);
        return rect;
    }
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for (x, y) in &all {
        x0 = x0.min(*x);
        x1 = x1.max(*x);
        y0 = y0.min(*y);
        y1 = y1.max(*y);
    }
    if x1 <= x0 {
        x1 = x0 + 1.0;
    }
    if y1 <= y0 {
        y1 = y0 + 1.0;
    }
    // Room left of the plot for the widest y label (#2136: they were cut).
    let font = egui::FontId::proportional(theme::type_scale::METADATA);
    let (lx, ly) = p.scale.logs();
    let label_w = [y0, y1].iter().map(|v| ui.fonts_mut(|f| f.layout_no_wrap(tick(*v, ly), font.clone(), Color32::WHITE).size().x)).fold(0.0f32, f32::max);
    let inner = egui::Rect::from_min_max(rect.min + egui::vec2(label_w + 10.0, 24.0), rect.max - egui::vec2(12.0, 24.0));
    let to = |x: f64, y: f64| {
        pos2(
            inner.left() + ((x - x0) / (x1 - x0)) as f32 * inner.width(),
            inner.bottom() - ((y - y0) / (y1 - y0)) as f32 * inner.height(),
        )
    };
    let colours = [
        Color32::from_rgb(31, 119, 180),
        Color32::from_rgb(255, 127, 14),
        Color32::from_rgb(44, 160, 44),
        Color32::from_rgb(214, 39, 40),
        Color32::from_rgb(148, 103, 189),
    ];
    let fmt = tick;
    let text = ui.visuals().text_color();
    painter.text(pos2(inner.left(), inner.bottom() + 4.0), egui::Align2::LEFT_TOP, fmt(x0, lx), font.clone(), text);
    painter.text(pos2(inner.right(), inner.bottom() + 4.0), egui::Align2::RIGHT_TOP, fmt(x1, lx), font.clone(), text);
    painter.text(pos2(inner.left() - 4.0, inner.bottom()), egui::Align2::RIGHT_BOTTOM, fmt(y0, ly), font.clone(), text);
    painter.text(pos2(inner.left() - 4.0, inner.top()), egui::Align2::RIGHT_TOP, fmt(y1, ly), font.clone(), text);
    painter.text(pos2(inner.center().x, rect.bottom() - 2.0), egui::Align2::CENTER_BOTTOM, &p.x_label, font.clone(), text);
    painter.text(pos2(rect.left() + 2.0, inner.top() - 4.0), egui::Align2::LEFT_BOTTOM, &p.y_label, font.clone(), text);
    painter.text(pos2(inner.center().x, rect.top() + 2.0), egui::Align2::CENTER_TOP, &p.title, egui::FontId::proportional(theme::type_scale::SUPPORTING), text);
    for (k, (name, pts)) in data.iter().enumerate() {
        let c = colours[k % colours.len()];
        let line: Vec<egui::Pos2> = pts.iter().map(|(x, y)| to(*x, *y)).collect();
        if line.len() > 1 {
            painter.add(egui::Shape::line(line.clone(), Stroke::new(1.5, c)));
        }
        for q in line {
            painter.circle_filled(q, 2.0, c);
        }
        painter.text(pos2(inner.right() - 4.0, inner.top() + 4.0 + (theme::type_scale::METADATA + 4.0) * k as f32), egui::Align2::RIGHT_TOP, name, font.clone(), c);
    }
    rect
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::EntityFiles as _;

    #[test]
    fn the_stages_are_listed_in_order() {
        assert_eq!(STAGES.len(), 7);
        assert_eq!(STAGES[0], "1. Dump Results");
        assert_eq!(STAGES[6], "Give Peer Review");
        assert_eq!(Stage::Respond.label(), "5. Respond to Peer Review");
    }

    #[test]
    fn evidence_opens_its_paper_or_artifact() {
        assert_eq!(evidence_opens("paper:wang2018"), Some(("wang2018".into(), None)));
        assert_eq!(evidence_opens("artifact:wang2018#fig-2"), Some(("wang2018".into(), Some("fig-2".into()))));
        assert_eq!(evidence_opens("#d1"), None);
        assert_eq!(evidence_opens("artifact:#x"), None);
    }

    #[test]
    fn a_log_axis_drops_what_it_cannot_show() {
        let header = vec!["x".to_string(), "a".into(), "b".into()];
        let rows = vec![vec!["1".to_string(), "10".into(), "0".into()], vec!["10".into(), "100".into(), "x".into()]];
        let p = Preview { scale: Scale::LogLog, y_columns: vec![1, 2], ..Preview::default() };
        let s = series(&header, &rows, &p);
        assert_eq!(s[0], ("a".to_string(), vec![(0.0, 1.0), (1.0, 2.0)]));
        assert!(s[1].1.is_empty(), "zero and text are not on a log axis");
        let p = Preview { y_columns: vec![2], ..Preview::default() };
        assert_eq!(series(&header, &rows, &p), vec![("b".to_string(), vec![(1.0, 0.0)])]);
    }

    /// #2136, maintainer acceptance 2026-12-17: "the line plot appears to
    /// connect the final data point back to the initial data point" (a
    /// series `N`, `built_height_cm` against `rmc`). The input, inspected
    /// before the renderer: `results_table.csv` stacks two runs, one per
    /// nuclear-data library, and both give the same `rmc` and
    /// `built_height_cm` for each N. In file order the line climbs through
    /// the first run, steps from its LAST point back to the FIRST, and
    /// retraces the curve. [`plot`] draws an open line through [`series`]
    /// in file order and closes nothing; the step is in the data.
    /// "Split by column…" on `library`, or "Split where x restarts", gives
    /// one series per run with no step back.
    #[test]
    fn a_stacked_results_table_steps_back_only_between_its_runs() {
        // Columns as in nee_soon/verification_and_validation/
        // htr10_seker_2026_10_07_10k/results_table.csv, cut to the four
        // that matter here; three of its N per library.
        let header: Vec<String> = ["library", "N", "built_height_cm", "rmc"].map(String::from).to_vec();
        let rows: Vec<Vec<String>> = [
            ["VIII.0", "10", "103.980", "0.931700"],
            ["VIII.0", "15", "152.969", "1.074407"],
            ["VIII.0", "20", "201.959", "1.158614"],
            ["VII.0", "10", "103.980", "0.931700"],
            ["VII.0", "15", "152.969", "1.074407"],
            ["VII.0", "20", "201.959", "1.158614"],
        ]
        .iter()
        .map(|r| r.map(String::from).to_vec())
        .collect();
        // The series as reported: named N, x = rmc, y = built_height_cm,
        // every row.
        let reported = report::Series { name: "N".into(), x_column: 3, y_column: 2, ..report::Series::default() };
        let p = Preview { series: vec![reported], ..Preview::default() };
        let all = series(&header, &rows, &p);
        assert_eq!(all[0].0, "N", "the series keeps its name");
        let pts = &all[0].1;
        let back: Vec<usize> = (1..pts.len()).filter(|&i| pts[i].0 < pts[i - 1].0).collect();
        assert_eq!(back, vec![3], "the one step back is where the second run starts");
        assert_eq!((pts[2], pts[3]), ((1.158614, 201.959), (0.9317, 103.98)), "from the last point to the first");

        // Split by the library column: two series, each without a step back.
        for split in [report::series_by_group(&rows, 3, 2, 0), report::series_by_restart(&header, &rows, 3, 2)] {
            let p = Preview { series: split, ..Preview::default() };
            let runs = series(&header, &rows, &p);
            assert_eq!(runs.len(), 2);
            for (_, pts) in &runs {
                assert_eq!(pts.len(), 3);
                assert!(pts.windows(2).all(|w| w[1].0 >= w[0].0), "{pts:?}");
            }
        }
    }

    /// Headless: create a report of each preset through the entry screen's
    /// own path, then draw every stage and the Give Peer Review window. It
    /// must not panic, and the wizard's nodes exist.
    #[test]
    fn a_dragged_node_lands_in_the_gap_it_was_dropped_in() {
        // Main nodes a b c; gaps 0..=3. Dragging a (0) to gap 2 (between b
        // and c) puts it at index 1 once it is taken out.
        assert_eq!(drop_index(Some(0), 2), 1);
        assert_eq!(drop_index(Some(2), 0), 0);
        assert_eq!(drop_index(Some(1), 1), 1, "its own gap leaves it where it is");
        assert_eq!(drop_index(None, 2), 2, "a subnode promoted to a main node");
        assert_eq!(concept_path("collection:reports/a/b"), "reports/a/b");
    }

    /// The concept map follows the report once saved (#2109); an ingest
    /// started from 2b links the paper to the claim; a reviewer DOCX's
    /// comments reach the list to add.
    #[test]
    fn the_map_follows_a_saved_report_and_ingests_link_to_the_claim() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = match KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false) {
            Ok(r) => r,
            Err(e) => panic!("{e:?}"),
        };
        crate::entity::EntityConfig::paper(crate::entity::CiteKey::parse("src").expect("key"), crate::entity::Access::Open)
            .save_paper(&root.paper_dir("src"))
            .expect("paper");
        let mut s = CraftReportState::default();
        assert!(s.create(&root, "Loop", Preset::ScientificJournal).is_some(), "{}", s.message);
        s.save_to_map(&root);
        let r = s.report.clone().expect("open");
        assert_eq!(r.header.fields.saved, Some(true), "{}", s.message);
        let first = r.roots(Section::Narrative)[0].clone();
        // A heading edit renames the concept.
        s.run(&root, ReportCommand::EditNode { doc: s.doc(), id: first.id.clone(), heading: Some("Why loops".into()), body: None, stance: None, now: now() });
        let c = first.fields.concept.clone().expect("stored");
        let entity = crate::entity::EntityConfig::load(&root.topics_dir().join(concept_path(&c))).expect("entity");
        assert_eq!(entity.name.as_deref(), Some("Why loops"));
        // A new node is stored too.
        let added = s.run(&root, ReportCommand::AddNode { doc: s.doc(), parent: None, section: Section::Narrative, heading: "Late".into(), body: String::new(), stance: None, now: now() }).expect("id");
        assert!(s.report.as_ref().and_then(|r| r.get(&added)).and_then(|i| i.fields.concept.clone()).is_some(), "{}", s.message);
        // #2135: the methods and results storylines were saved too, and a
        // node added to one later is stored; a framing node is not.
        let r = s.report.clone().expect("open");
        assert!(r.roots(Section::Methods).iter().chain(r.roots(Section::ResultsDiscussion).iter()).all(|n| n.fields.concept.is_some()), "{}", s.message);
        let method = s.run(&root, ReportCommand::AddNode { doc: s.doc(), parent: None, section: Section::Methods, heading: "Late method".into(), body: String::new(), stance: None, now: now() }).expect("id");
        let sub = s.run(&root, ReportCommand::AddNode { doc: s.doc(), parent: Some(method.clone()), section: Section::Narrative, heading: "Detail".into(), body: String::new(), stance: None, now: now() }).expect("id");
        let framing = s.run(&root, ReportCommand::AddNode { doc: s.doc(), parent: None, section: Section::Introduction, heading: "Opening".into(), body: String::new(), stance: None, now: now() }).expect("id");
        let concept = |s: &CraftReportState, id: &str| s.report.as_ref().and_then(|r| r.get(id)).and_then(|i| i.fields.concept.clone());
        let m = concept(&s, &method).expect("the late method is stored");
        assert!(m.contains("/methods-and-methodology/"), "{m}");
        assert_eq!(concept(&s, &sub), Some(format!("{m}/detail")), "a subnode follows its parent's section");
        assert_eq!(concept(&s, &framing), None, "framing stays off the map");
        // An ingest from 2b links the paper to the claim, and the map.
        s.ingest_claim = Some((s.open.clone().expect("open"), first.id.clone()));
        s.link_ingested(&root, "src");
        let r = s.report.clone().expect("open");
        assert_eq!(r.get(&first.id).expect("claim").links, vec![("paper:src".to_string(), RelationKind::RelatedTo)], "{}", s.message);
        assert!(s.ingest_claim.is_none());
        let all = crate::relation::connections_all(&root);
        assert!(
            all.iter().any(|r| r.source == "paper:src" && r.target == c && r.kind == RelationKind::RelatedTo),
            "the paper is related to the claim's concept on the map: {all:?} {}",
            s.message
        );
        // A reviewer DOCX: its comment is listed to add.
        let docx = d.path().join("r2.docx");
        let file = std::fs::File::create(&docx).expect("file");
        docx_rs::Docx::new()
            .add_paragraph(
                docx_rs::Paragraph::new()
                    .add_comment_start(docx_rs::Comment::new(1).author("R2").add_paragraph(docx_rs::Paragraph::new().add_run(docx_rs::Run::new().add_text("Explain the loop."))))
                    .add_run(docx_rs::Run::new().add_text("The loop"))
                    .add_comment_end(1),
            )
            .build()
            .pack(file)
            .expect("pack");
        s.keep_reviewer_document(&root, &docx);
        assert_eq!(s.split, vec!["R2: Explain the loop.".to_string()], "{}", s.message);
        assert!(s.paste.contains("The loop"));
    }

    /// The page records each change for Undo and Redo; a step that
    /// changes the concept map clears the history.
    #[test]
    fn the_page_undoes_and_redoes_and_forgets_at_the_map() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = match KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false) {
            Ok(r) => r,
            Err(e) => panic!("{e:?}"),
        };
        let mut s = CraftReportState::default();
        assert!(s.create(&root, "Loop", Preset::ScientificJournal).is_some(), "{}", s.message);
        let roots = |s: &CraftReportState| s.report.as_ref().map(|r| r.roots(Section::Narrative).len()).unwrap_or(0);
        let n = roots(&s);
        s.run(&root, ReportCommand::AddNode { doc: s.doc(), parent: None, section: Section::Narrative, heading: "Extra".into(), body: String::new(), stance: None, now: now() });
        assert_eq!(roots(&s), n + 1);
        s.step_history(&root, false);
        assert_eq!(roots(&s), n, "{}", s.message);
        s.step_history(&root, true);
        assert_eq!(roots(&s), n + 1, "{}", s.message);
        s.save_to_map(&root);
        assert!(!s.history.can_undo() && !s.history.can_redo(), "the map cannot be undone");
        s.run(&root, ReportCommand::AddNode { doc: s.doc(), parent: None, section: Section::Narrative, heading: "More".into(), body: String::new(), stance: None, now: now() });
        s.files_replaced(&root);
        assert!(!s.history.can_undo() && s.report.is_some());
        std::fs::remove_dir_all(store::report_dir(&root, s.open.as_deref().unwrap_or("-"))).expect("rm");
        s.files_replaced(&root);
        assert!(s.open.is_none(), "a report that is gone goes back to the list");
    }

    /// A journal report open at the storyline, its first main node's
    /// heading set to `heading`: the state, the index and that node's id.
    fn storyline_with(root: &KovanRoot, heading: &str) -> (CraftReportState, KnowledgeIndex, String) {
        let mut s = CraftReportState::default();
        assert!(s.create(root, "Loop", Preset::ScientificJournal).is_some(), "{}", s.message);
        s.stage = Stage::Narrative;
        let first = s.report.as_ref().expect("open").roots(Section::Narrative)[0].id.clone();
        s.run(root, ReportCommand::EditNode { doc: s.doc(), id: first.clone(), heading: Some(heading.into()), body: None, stance: None, now: now() });
        (s, KnowledgeIndex::rebuild(root), first)
    }

    /// One 1280×2000 frame of the page with `events`.
    fn page_frame(ctx: &egui::Context, s: &mut CraftReportState, root: &KovanRoot, index: &KnowledgeIndex, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 2000.0))),
            events,
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| {
            let _ = s.ui(ui, Some(root), Some(index));
        });
    }

    /// #2135: a new Scientific Journal report's Narrative stage has three
    /// wizards, Intro / lit review, Results and discussion, Methods and
    /// methodology, each scaffolding its own storyline: the wizards side by
    /// side at 1280 pt and stacked at phone width ("Stack them"); the
    /// storylines always three linear rows, one under another, in the
    /// paper's order: intro, methods, results ("Storyline is linear, Left
    /// to right, 3 rows"; "it is in paper order"). A Business report keeps
    /// one.
    #[test]
    fn a_journal_narrative_has_three_wizards_and_three_storyline_rows_in_paper_order() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let (mut s, index, _) = storyline_with(&root, "Main claim");
        let r = s.report.clone().expect("open");
        assert_eq!(r.roots(Section::ResultsDiscussion).len(), 5);
        assert_eq!(r.roots(Section::Methods).len(), 4);
        let rects = |width: f32, s: &mut CraftReportState| {
            let ctx = egui::Context::default();
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 8000.0))),
                    ..Default::default()
                };
                let _ = ctx.run_ui(input, |ui| {
                    let _ = s.ui(ui, Some(&root), Some(&index));
                });
            }
            let at = |id: egui::Id, what: &str| match ctx.read_response(id) {
                Some(resp) => resp.rect,
                None => panic!("no {what} at {width} pt"),
            };
            // Paper order: intro, methods, results.
            let rows = [Section::Narrative, Section::Methods, Section::ResultsDiscussion]
                .map(|sec| at(egui::Id::new(("craft-storyline-drop", sec.label())), "storyline"));
            let wizards = [Section::Narrative, Section::ResultsDiscussion, Section::Methods].map(|sec| {
                at(egui::Id::new(("craft-wizard-area", sec.label())), "wizard")
            });
            (rows, wizards)
        };
        let (rows, wizards) = rects(1280.0, &mut s);
        assert!(rows[0].max.y <= rows[1].min.y && rows[1].max.y <= rows[2].min.y, "rows in paper order: {rows:?}");
        assert!(rows.iter().all(|a| (a.min.x - rows[0].min.x).abs() < 1.0), "each row starts at the left: {rows:?}");
        assert!(wizards[0].max.x <= wizards[1].min.x && wizards[1].max.x <= wizards[2].min.x, "wizards side by side: {wizards:?}");
        assert!(wizards.iter().all(|w| w.max.y <= rows[0].min.y), "wizards above the storylines");
        let (rows, wizards) = rects(400.0, &mut s);
        assert!(rows[0].max.y <= rows[1].min.y && rows[1].max.y <= rows[2].min.y, "rows in paper order: {rows:?}");
        assert!(wizards[0].max.y <= wizards[1].min.y && wizards[1].max.y <= wizards[2].min.y, "wizards stacked: {wizards:?}");
        assert!(rows.iter().chain(wizards.iter()).all(|a| a.max.x <= 400.0 + 1.0), "nothing clipped sideways");
        let mut b = CraftReportState::default();
        assert!(b.create(&root, "Brief", Preset::BusinessManagement).is_some());
        let r = b.report.clone().expect("open");
        assert!(r.roots(Section::ResultsDiscussion).is_empty() && r.roots(Section::Methods).is_empty());
    }

    /// Maintainer, 2026-12-21: each of Craft Narrative's three storyline
    /// rows (intro / literature review, methods, results and discussion)
    /// folds vertically.
    ///
    /// Methodology: the journal storyline drawn headless at 1280 pt; a real
    /// click on the Methods row's header, frames drawn past the fold's
    /// animation; then a second click. Pass: all three rows open at first;
    /// folded, the Methods row's area is gone, the other two stay, and the
    /// Results row moves up; the second click brings it back.
    ///
    /// Result (2026-12-21): passes.
    #[test]
    fn each_storyline_row_folds_vertically() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let (mut s, index, _) = storyline_with(&root, "Main claim");
        let ctx = egui::Context::default();
        theme::GuiTheme::default().apply(&ctx);
        theme::apply_type_scale(&ctx);
        let frame = |s: &mut CraftReportState, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 8000.0))),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                let _ = s.ui(ui, Some(&root), Some(&index));
            })
        };
        let settle = |s: &mut CraftReportState| {
            let mut out = frame(s, Vec::new());
            for _ in 0..40 {
                std::thread::sleep(std::time::Duration::from_millis(5));
                out = frame(s, Vec::new());
            }
            out
        };
        let row = |sec: Section| ctx.read_response(egui::Id::new(("craft-storyline-drop", sec.label()))).map(|r| r.rect);
        let out = settle(&mut s);
        let open = [Section::Narrative, Section::Methods, Section::ResultsDiscussion].map(row);
        assert!(open.iter().all(Option::is_some), "all three rows open at first: {open:?}");
        let header = format!("Storyline: {}", column_title(Section::Methods));
        let at = out
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.job.text == header => Some(t.galley.rect.translate(t.pos.to_vec2()).center()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{header} is drawn"));
        let _ = frame(&mut s, click(at));
        let _ = settle(&mut s);
        assert!(row(Section::Methods).is_none(), "the Methods row is folded");
        let (intro, results) = (row(Section::Narrative).expect("intro stays"), row(Section::ResultsDiscussion).expect("results stay"));
        assert!(results.min.y < open[2].expect("open").min.y - 50.0, "results moves up: {results:?} from {:?}", open[2]);
        assert!(intro.max.y <= results.min.y, "still in paper order");
        let _ = frame(&mut s, click(at));
        let _ = settle(&mut s);
        assert!(row(Section::Methods).is_some(), "a second click opens it again");
    }

    fn click(at: egui::Pos2) -> Vec<egui::Event> {
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        vec![egui::Event::PointerMoved(at), button(true), button(false)]
    }

    /// #2131 B and C. A report is renamed in place: Escape cancels, Enter
    /// saves the header's title only (slug, folder and nodes unchanged, the
    /// All Reports list shows the new name). A main node's **Literature**
    /// opens 2b with that node selected, writing nothing.
    #[test]
    fn a_report_is_retitled_in_place_and_a_node_opens_its_literature_review() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let (mut s, index, first) = storyline_with(&root, "Main claim");
        let slug = s.open.clone().expect("open");
        let before = s.report.clone().expect("open");
        let ctx = egui::Context::default();
        page_frame(&ctx, &mut s, &root, &index, Vec::new());
        let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        // Escape cancels.
        s.retitle = Some("Discarded".into());
        page_frame(&ctx, &mut s, &root, &index, vec![key(egui::Key::Escape)]);
        assert!(s.retitle.is_none());
        assert_eq!(s.report.as_ref().map(|r| r.title()), Some("Loop"));
        // Enter saves.
        s.retitle = Some("Loop".into());
        ctx.memory_mut(|m| m.request_focus(egui::Id::new("craft-report-retitle")));
        page_frame(&ctx, &mut s, &root, &index, Vec::new());
        page_frame(&ctx, &mut s, &root, &index, vec![egui::Event::Text(" stability".into())]);
        page_frame(&ctx, &mut s, &root, &index, vec![key(egui::Key::Enter)]);
        page_frame(&ctx, &mut s, &root, &index, Vec::new());
        let after = s.report.clone().expect("open");
        assert_eq!(after.title(), "Loop stability", "{}", s.message);
        assert_eq!(s.open.as_deref(), Some(slug.as_str()), "same report");
        let listed: Vec<String> = store::list(&root).into_iter().map(|e| e.title).collect();
        assert_eq!(listed, vec!["Loop stability".to_string()]);
        let nodes = |r: &Report| r.items.iter().filter(|i| i.fields.role == Role::Node).map(|i| (i.id.clone(), i.heading.clone())).collect::<Vec<_>>();
        assert_eq!(nodes(&after), nodes(&before), "nodes untouched");
        // Literature Review for a node: navigation only.
        let text = store::report_text(&root, &slug).expect("text");
        s.review_literature_for(&first);
        assert_eq!((s.stage, s.selected.as_deref()), (Stage::Literature, Some(first.as_str())));
        page_frame(&ctx, &mut s, &root, &index, Vec::new());
        assert_eq!(store::report_text(&root, &slug).expect("text"), text, "nothing written");
    }

    /// Export Bibliography (#2132): the literature stage draws the button,
    /// and the export writes the cited references to the report's
    /// `exports/references.bib`, names the missing one and changes nothing
    /// in the report.
    #[test]
    fn export_bibliography_writes_the_cited_references_and_names_the_missing() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let (mut s, index, first) = storyline_with(&root, "Main claim");
        let slug = s.open.clone().expect("open");
        s.run(&root, ReportCommand::Link { doc: s.doc(), from: first.clone(), target: "paper:wang2018".into(), kind: RelationKind::Supports, now: now() });
        s.run(&root, ReportCommand::Link { doc: s.doc(), from: first.clone(), target: "paper:gone2001".into(), kind: RelationKind::Supports, now: now() });
        std::fs::write(root.bibliography_path(), "@article{wang2018,\n  title = {Pebble Flow},\n}\n").expect("bib");
        let text = store::report_text(&root, &slug).expect("text");
        let ctx = egui::Context::default();
        s.stage = Stage::Literature;
        page_frame(&ctx, &mut s, &root, &index, Vec::new());
        let r = s.report.clone().expect("open");
        // The click asks where to save, in the report's folder, writing nothing.
        let mut action = None;
        s.export_bibliography(&root, &r, &mut action);
        match action {
            Some(CraftAction::SaveBibliography { dir, file_name }) => {
                assert_eq!((dir, file_name), (store::report_dir(&root, &slug), format!("{slug}.bib")));
            }
            other => panic!("{other:?}"),
        }
        assert!(!store::report_dir(&root, &slug).join("exports").exists(), "nothing written before a file is chosen");
        // The chosen file gets the references; the missing key is named.
        let chosen = d.path().join("elsewhere").join("paper.bib");
        s.save_bibliography(&chosen);
        let out = std::fs::read_to_string(&chosen).expect("written");
        assert!(out.contains("@article{wang2018") && out.contains("Pebble Flow"), "{out}");
        assert!(s.message.contains("1 of 2") && s.message.contains("gone2001"), "{}", s.message);
        assert_eq!(store::report_text(&root, &slug).expect("text"), text, "report untouched");
        // The next export opens where the last one was saved.
        let mut action = None;
        s.export_bibliography(&root, &r, &mut action);
        assert!(matches!(action, Some(CraftAction::SaveBibliography { ref dir, .. }) if *dir == d.path().join("elsewhere")), "{action:?}");
        // A pick with nothing pending writes nothing.
        s.pending_bibliography = None;
        s.save_bibliography(&d.path().join("stray.bib"));
        assert!(!d.path().join("stray.bib").exists());
    }

    /// Click-to-edit: a click inside a heading puts the caret where it
    /// landed and selects nothing (maintainer, 2026-12-16: "without
    /// automatically selecting all text").
    #[test]
    fn a_click_places_the_caret_and_selects_nothing() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let heading = "Natural circulation stays stable";
        let (mut s, index, first) = storyline_with(&root, heading);
        let ctx = egui::Context::default();
        for _ in 0..2 {
            page_frame(&ctx, &mut s, &root, &index, Vec::new());
        }
        let rect = ctx.read_response(heading_id(&first, Place::Card)).expect("heading drawn").rect;
        let at = egui::pos2(rect.left() + 60.0, rect.top() + 12.0);
        page_frame(&ctx, &mut s, &root, &index, click(at));
        page_frame(&ctx, &mut s, &root, &index, Vec::new());
        assert!(ctx.memory(|m| m.has_focus(heading_id(&first, Place::Card))), "the click focuses the heading");
        let range = egui::TextEdit::load_state(&ctx, heading_id(&first, Place::Card)).and_then(|st| st.cursor.char_range()).expect("caret");
        assert_eq!(range.primary, range.secondary, "nothing is selected");
        let n = heading.chars().count();
        let at = range.primary.index.0;
        assert!(at > 0 && at < n, "the caret is where the click landed: {at}");
    }

    /// A node added empty takes the keyboard focus: typing goes straight
    /// into it, and Enter saves it.
    #[test]
    fn a_new_empty_node_takes_the_keyboard_focus() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let (mut s, index, first) = storyline_with(&root, "Main");
        let ctx = egui::Context::default();
        page_frame(&ctx, &mut s, &root, &index, Vec::new());
        let new = s.run(&root, ReportCommand::AddNode {
            doc: s.doc(), parent: Some(first.clone()), section: Section::Narrative, heading: String::new(),
            body: String::new(), stance: None, now: now(),
        }).expect("added");
        page_frame(&ctx, &mut s, &root, &index, Vec::new());
        assert!(ctx.memory(|m| m.has_focus(heading_id(&new, Place::Card))), "the new node is focused");
        page_frame(&ctx, &mut s, &root, &index, vec![egui::Event::Text("Pump trips are rare".into())]);
        assert_eq!(s.buffers.get(&new).map(|b| b.0.as_str()), Some("Pump trips are rare"), "typing lands in the new heading");
        let enter = egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        page_frame(&ctx, &mut s, &root, &index, vec![enter]);
        page_frame(&ctx, &mut s, &root, &index, Vec::new());
        let r = s.report.as_ref().expect("open");
        assert_eq!(r.get(&new).map(|i| i.heading.as_str()), Some("Pump trips are rare"), "{}", s.message);
        // A wizard answer typed in its own box is not empty: no focus jump.
        assert!(s.focus.is_none());
    }

    /// A long heading wraps inside its 320 pt card and grows downwards; a
    /// long subnode heading does too, beside its grip.
    #[test]
    fn a_long_heading_wraps_inside_its_card() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let long = "The heater power steps show that natural circulation in the TUAS loop settles within minutes, even at the lowest power, which matters for passive decay heat removal";
        let (mut s, index, first) = storyline_with(&root, long);
        let sub = s.run(&root, ReportCommand::AddNode {
            doc: s.doc(), parent: Some(first.clone()), section: Section::Narrative, heading: long.into(),
            body: String::new(), stance: None, now: now(),
        }).expect("added");
        let ctx = egui::Context::default();
        for _ in 0..3 {
            page_frame(&ctx, &mut s, &root, &index, Vec::new());
        }
        for id in [&first, &sub] {
            let rect = ctx.read_response(heading_id(id, Place::Card)).expect("drawn").rect;
            assert!(rect.width() <= 321.0, "{id}: {rect:?} wider than its card");
            assert!(rect.height() > 3.0 * theme::type_scale::PROMINENT, "{id}: {rect:?} did not wrap");
        }
    }

    /// #2125 visual check: pictures of All Reports, a report's storyline
    /// and Peer Review under the top bar, in Gruvbox Dark, at a 1280×800
    /// window, the same window at 150 % (853×533 points) and phone width.
    /// `KOVAN_SHOT_DIR` keeps them. Asserts that nothing is wider than the
    /// window and that Home is the selected Craft Report tab.
    #[test]
    fn craft_report_pictures_at_default_and_larger_scale() {
        use super::super::{tab_groups::Group, DigitiseApp, View};
        let d = tempfile::tempdir().expect("tempdir");
        let root = match KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false) {
            Ok(r) => r,
            Err(e) => panic!("{e:?}"),
        };
        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        let root = app.home.root().cloned().expect("root");
        let index = KnowledgeIndex::rebuild(&root);
        assert!(app.craft.create(&root, "Natural circulation in the TUAS loop: what the heater power steps show", Preset::ScientificJournal).is_some());
        assert!(app.craft.create(&root, "HTR-10 decay heat brief", Preset::BusinessManagement).is_some());
        app.group = Group::CraftReport;
        app.view = View::CraftReport;
        for e in std::fs::read_dir(store::reports_dir(&root)).expect("reports").flatten() {
            let slug = e.file_name().to_string_lossy().to_string();
            if let Err(err) = store::load(&root, &slug) {
                panic!("{slug}: {err}");
            }
        }
        assert_eq!(store::list(&root).len(), 2, "both reports are listed");
        let dir = std::env::var_os("KOVAN_SHOT_DIR").map(std::path::PathBuf::from);
        let tmp = tempfile::tempdir().expect("tempdir");
        let out_dir = dir.unwrap_or_else(|| tmp.path().to_path_buf());
        let mut shots = super::super::headless_shot::Shooter::default();
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        bugis::Theme::GruvboxDark.apply(&ctx);
        let bg = ctx.global_style().visuals.panel_fill;
        let sizes = [("1280x800", egui::vec2(1280.0, 800.0)), ("150pc", egui::vec2(853.0, 533.0)), ("phone", egui::vec2(390.0, 800.0))];
        // #2136: Dump Results pictures, from a European-locale CSV and a PNG.
        let data = tempfile::tempdir().expect("tempdir");
        let csv = data.path().join("Heater power step.csv");
        std::fs::write(&csv, "\u{feff}time (s);\"T inlet (K)\";\"T outlet (K)\"\r\n0;300,0;300,0\r\n10;300,4;305,1\r\n20;301,2;311,8\r\n30;302,0;316,0\r\n").expect("csv");
        let png = data.path().join("Loop photo.png");
        image::RgbImage::from_fn(320, 200, |x, y| image::Rgb([(x * 255 / 320) as u8, (y * 255 / 200) as u8, 128])).save(&png).expect("png");
        let runs = data.path().join("Three power steps.csv");
        std::fs::write(&runs, "time (s),T outlet (K)\n0,300\n10,305\n20,311\n0,300\n10,303\n20,307\n0,300\n10,301\n20,303\n").expect("csv");
        for page in ["all-reports", "storyline", "dump-graph", "dump-table", "dump-series", "dump-png", "peer-review"] {
            match page {
                "all-reports" => {
                    app.view = View::CraftReport;
                    app.craft.go_home();
                }
                "storyline" => {
                    // The journal report, its first template node dragged
                    // under the second: the wizard offers it back.
                    app.view = View::CraftReport;
                    let journal = store::list(&root).into_iter().find(|e| e.preset == Preset::ScientificJournal).expect("journal");
                    app.craft.open_report(&root, &journal.slug);
                    let roots: Vec<String> = app.craft.report.as_ref().expect("open").roots(Section::Narrative).iter().map(|n| n.id.clone()).collect();
                    app.craft.move_node(&root, &roots[0], Some(roots[1].clone()), Section::Narrative, 0);
                    // A second subnode, so the move-up and move-down icons draw.
                    let doc = app.craft.doc();
                    app.craft.run(&root, ReportCommand::AddNode {
                        doc, parent: Some(roots[1].clone()), section: Section::Narrative, heading: "Pump trips are rare, but when one happens the loop must still remove decay heat by natural circulation alone".into(),
                        body: String::new(), stance: None, now: now(),
                    });
                    let r = app.craft.report.clone().expect("open");
                    assert_eq!(r.missing_template_nodes(Section::Narrative).len(), 1, "{}", app.craft.message);
                    app.craft.stage = Stage::Narrative;
                }
                "dump-graph" => {
                    app.craft.stage = Stage::Dump;
                    app.craft.import_result(&root, &csv);
                    assert!(app.craft.dataset.is_some(), "{}", app.craft.message);
                }
                "dump-table" => {
                    let id = app.craft.dataset.clone().expect("dataset");
                    let mut p = app.craft.report.as_ref().and_then(|r| r.get(&id)).and_then(|i| i.fields.preview.clone()).expect("preview");
                    p.mode = PreviewMode::Table;
                    app.craft.preview = Some((id, p));
                }
                "dump-series" => {
                    // Stacked runs, split where x restarts (#2136).
                    app.craft.import_result(&root, &runs);
                    let id = app.craft.dataset.clone().expect("dataset");
                    let (h, rows) = report::csv_table(&std::fs::read_to_string(&runs).expect("csv"));
                    let mut p = Preview::default();
                    p.series = report::series_by_restart(&h, &rows, 0, 1);
                    assert_eq!(p.series.len(), 3);
                    p.title = "Outlet temperature, three heater power steps".into();
                    app.craft.preview = Some((id, p));
                }
                "dump-png" => {
                    app.craft.import_result(&root, &png);
                    assert!(app.craft.message.is_empty(), "{}", app.craft.message);
                }
                _ => app.view = View::PeerReview,
            }
            // Tall enough to show the storyline cards under the wizard.
            let tall = [("tall", egui::vec2(1280.0, 2000.0))];
            let tall_dump = [("tall", egui::vec2(853.0, 1600.0))];
            let extra: &[(&str, egui::Vec2)] = match page {
                "storyline" => &tall,
                "dump-graph" | "dump-series" => &tall_dump,
                _ => &[],
            };
            for &(name, size) in extra.iter().chain(sizes.iter()) {
                let mut frame = |app: &mut DigitiseApp| {
                    shots.frame(&ctx, size, |ui| {
                        egui::Panel::top("topbar").show(ui, |ui| app.top_bar(ui));
                        egui::CentralPanel::default().show(ui, |ui| {
                            egui::ScrollArea::vertical().show(ui, |ui| {
                                if app.view == View::PeerReview {
                                    let _ = app.craft.peer_review_page(ui, Some(&root));
                                } else {
                                    let _ = app.craft.ui(ui, Some(&root), Some(&index));
                                }
                            });
                        });
                    })
                };
                for _ in 0..3 {
                    let _ = frame(&mut app);
                }
                let out = frame(&mut app);
                let used = ctx.globally_used_rect();
                shots.save(&ctx, out, size, bg, &out_dir.join(format!("craft-{page}-{name}.png")));
                assert!(used.width() <= size.x + 1.0, "{page} {name}: {used:?} wider than {size:?}");
            }
            if page == "all-reports" {
                assert!(!app.craft.editing() && app.view == View::CraftReport, "Home shows All Reports");
            }
        }
    }

    /// 2026-12-17 (maintainer: "a way to delete my datasets ... under dump
    /// results, like a delete button"; "Delete should remove the file on
    /// disk"; "Warn about the undo being unable to restore"): Delete asks
    /// first, then removes the dataset, its preview and its file, and
    /// clears Undo, which cannot restore it.
    /// Methodology: a report with one imported CSV, Dump Results drawn
    /// headless at 1000 x 900 pt; the row's Delete is pressed by drawing
    /// with the confirmation state it sets, then [`CraftReportState::delete_dataset`]
    /// runs as the confirmation's Delete does.
    ///
    /// Result (2026-12-17): passes.
    #[test]
    fn a_dataset_is_deleted_with_its_file_after_asking() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let mut s = CraftReportState::default();
        assert!(s.create(&root, "Loop", Preset::ScientificJournal).is_some(), "{}", s.message);
        let csv = d.path().join("flow.csv");
        std::fs::write(&csv, "t,m\n0,1\n1,2\n").expect("csv");
        s.import_result(&root, &csv);
        s.stage = Stage::Dump;
        let count = |s: &CraftReportState| s.report.as_ref().map(|r| r.of_role(Role::Dataset).len()).unwrap_or(0);
        assert_eq!(count(&s), 1);
        let id = s.report.as_ref().and_then(|r| r.of_role(Role::Dataset).first().map(|i| i.id.clone())).expect("dataset");
        s.dataset = Some(id.clone());
        // Asking draws the confirmation and deletes nothing.
        s.confirm_dataset_delete = Some(id.clone());
        let ctx = egui::Context::default();
        theme::GuiTheme::default().apply(&ctx);
        theme::apply_type_scale(&ctx);
        let size = egui::vec2(1000.0, 900.0);
        let mut shots = super::super::headless_shot::Shooter::default();
        let mut out = None;
        for _ in 0..3 {
            out = Some(shots.frame(&ctx, size, |ui| {
                let _ = s.ui(ui, Some(&root), None);
            }));
        }
        if let Ok(dir) = std::env::var("KOVAN_SHOT_DIR") {
            let path = std::path::Path::new(&dir).join("craft-dataset-delete-confirm.png");
            shots.save(&ctx, out.expect("a frame"), size, egui::Color32::from_gray(30), &path);
        }
        assert_eq!(count(&s), 1, "nothing goes before the answer");
        assert_eq!(s.confirm_dataset_delete.as_deref(), Some(id.as_str()), "still asking");
        // The confirmation's Delete.
        s.delete_dataset(&root, &id);
        assert!(s.message.is_empty(), "{}", s.message);
        assert_eq!(count(&s), 0, "the dataset is gone");
        assert!(s.dataset.is_none() && s.confirm_dataset_delete.is_none());
        let slug = s.open.clone().expect("open");
        assert!(!store::report_dir(&root, &slug).join("data").join("flow.csv").exists(), "the file is deleted");
        assert!(!s.history.can_undo(), "Undo cannot bring it back, so it is cleared");
    }

    /// Maintainer, 2026-12-21: Craft Report's second row is Home |
    /// Current paper | Peer Review | Bibliography; Current paper shows the
    /// open report and is greyed out when none is open.
    ///
    /// Methodology: the app's top bar and the Craft Report page drawn
    /// headless at 1000 x 700 pt, pressed by real clicks on the drawn
    /// labels: with no report, Current paper changes nothing; with one open
    /// and Home showing, it brings back the report's stages, and Home
    /// returns to the list with the report still open.
    ///
    /// Result (2026-12-21): passes.
    #[test]
    fn current_paper_shows_the_open_report_and_is_greyed_without_one() {
        use super::super::{tab_groups::Group, DigitiseApp, View};
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        let root = app.home.root().cloned().expect("root");
        app.group = Group::CraftReport;
        app.view = View::CraftReport;
        let ctx = egui::Context::default();
        theme::GuiTheme::default().apply(&ctx);
        theme::apply_type_scale(&ctx);
        let size = egui::vec2(1000.0, 700.0);
        let mut shots = super::super::headless_shot::Shooter::default();
        let mut draw = |app: &mut DigitiseApp, events: Vec<egui::Event>| {
            shots.frame_with_events(&ctx, size, events, |ui| {
                egui::Panel::top("topbar").show(ui, |ui| app.top_bar(ui));
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = app.craft.ui(ui, Some(&root), None);
                });
            })
        };
        let at = |out: &egui::FullOutput, label: &str| {
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) if t.galley.job.text == label => Some(t.galley.rect.translate(t.pos.to_vec2()).center()),
                    _ => None,
                })
                .next()
                .unwrap_or_else(|| panic!("{label} is drawn"))
        };
        let mut click = |app: &mut DigitiseApp, label: &str| {
            let mut out = draw(app, Vec::new());
            for _ in 0..2 {
                out = draw(app, Vec::new());
            }
            let pos = at(&out, label);
            for pressed in [true, false] {
                let _ = draw(app, vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::default() },
                ]);
            }
            let tabs = draw(app, Vec::new());
            let x = |l: &str| at(&tabs, l).x;
            assert!(x("Home") < x("Current paper") && x("Current paper") < x("Peer Review"), "between Home and Peer Review");
        };
        // No report: drawn, greyed, and a click does nothing.
        click(&mut app, "Current paper");
        assert!(app.craft.open_title().is_none() && !app.craft.editing() && app.view == View::CraftReport);
        // A report open, Home showing: Current paper brings it back.
        assert!(app.craft.create(&root, "Loop", Preset::ScientificJournal).is_some(), "{}", app.craft.message);
        app.craft.go_home();
        assert!(!app.craft.editing());
        click(&mut app, "Current paper");
        assert!(app.craft.editing(), "the open report's stages show");
        assert_eq!(app.craft.open_title().as_deref(), Some("Loop"));
        // Home: the list, the report still open behind it.
        click(&mut app, "Home");
        assert!(!app.craft.editing() && app.craft.open_title().is_some());
        // From another Craft Report tab too.
        click(&mut app, "Bibliography");
        assert_eq!(app.view, View::Bibliography);
        click(&mut app, "Current paper");
        assert!(app.view == View::CraftReport && app.craft.editing());
    }

    /// Maintainer, 2026-12-21: each Dump Results row is `[Delete] [name]
    /// … [Manage connections]`, and Manage connections adds and removes the
    /// dataset's links to Results & Discussion nodes and subnodes.
    ///
    /// Methodology: a Scientific Journal report with one imported CSV and a
    /// subnode added under its first Results & Discussion node; the panel
    /// drawn headless open at 1000 and 400 pt (set `KOVAN_SHOT_DIR` for the
    /// pictures); then the panel's edits, through
    /// [`CraftReportState::set_dataset_connection`]: link the main node and
    /// the subnode, change the subnode's kind, unlink the main node.
    ///
    /// Result (2026-12-21): passes.
    #[test]
    fn manage_connections_links_a_dataset_to_results_nodes_and_subnodes() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let mut s = CraftReportState::default();
        assert!(s.create(&root, "Loop", Preset::ScientificJournal).is_some(), "{}", s.message);
        let csv = d.path().join("flow.csv");
        std::fs::write(&csv, "t,m\n0,1\n1,2\n").expect("csv");
        s.import_result(&root, &csv);
        let r = s.report.clone().expect("open");
        let data = r.of_role(Role::Dataset).first().map(|i| i.id.clone()).expect("dataset");
        let main = r.roots(Section::ResultsDiscussion).first().map(|i| i.id.clone()).expect("a results node");
        let sub = s
            .run(&root, ReportCommand::AddNode {
                doc: s.doc(), parent: Some(main.clone()), section: Section::ResultsDiscussion, heading: "Mass flow rises".into(),
                body: String::new(), stance: None, now: now(),
            })
            .expect("subnode");
        let r = s.report.clone().expect("open");
        let listed: Vec<String> = results_nodes(&r).iter().map(|(n, _)| n.id.clone()).collect();
        let at = |id: &str| listed.iter().position(|i| i == id).expect("listed");
        assert_eq!(at(&sub), at(&main) + 1, "the subnode is listed under its main node");
        assert_eq!(results_nodes(&r)[at(&sub)].1, 1, "one level down");
        s.stage = Stage::Dump;
        s.manage_connections = Some(data.clone());
        for width in [1000.0, 400.0] {
            let ctx = egui::Context::default();
            theme::GuiTheme::default().apply(&ctx);
            theme::apply_type_scale(&ctx);
            let size = egui::vec2(width, 900.0);
            let mut shots = super::super::headless_shot::Shooter::default();
            let mut out = None;
            for _ in 0..3 {
                out = Some(shots.frame(&ctx, size, |ui| {
                    let _ = s.ui(ui, Some(&root), None);
                }));
            }
            if let Ok(dir) = std::env::var("KOVAN_SHOT_DIR") {
                let path = std::path::Path::new(&dir).join(format!("craft-dataset-connections-{width}.png"));
                shots.save(&ctx, out.expect("a frame"), size, egui::Color32::from_gray(30), &path);
            }
        }
        assert_eq!(s.manage_connections.as_deref(), Some(data.as_str()), "drawing changes nothing");
        let target = format!("#{data}");
        let kind = |s: &CraftReportState, node: &str| {
            s.report.as_ref().and_then(|r| r.get(node)).and_then(|n| n.links.iter().find(|(t, _)| *t == target).map(|(_, k)| *k))
        };
        s.set_dataset_connection(&root, &main, &data, Some(RelationKind::Supports));
        s.set_dataset_connection(&root, &sub, &data, Some(RelationKind::Supports));
        assert!(s.message.is_empty(), "{}", s.message);
        assert_eq!(kind(&s, &main), Some(RelationKind::Supports));
        assert_eq!(kind(&s, &sub), Some(RelationKind::Supports));
        s.set_dataset_connection(&root, &sub, &data, Some(RelationKind::Validates));
        assert_eq!(kind(&s, &sub), Some(RelationKind::Validates), "the kind changes, the link stays one");
        s.set_dataset_connection(&root, &main, &data, None);
        assert_eq!(kind(&s, &main), None, "unlinked");
        assert_eq!(kind(&s, &sub), Some(RelationKind::Validates), "the other link stays");
        let r = s.report.clone().expect("open");
        assert_eq!(r.get(&sub).map(|n| n.links.iter().filter(|(t, _)| *t == target).count()), Some(1));
        assert!(r.get(&data).is_some(), "the dataset stays");
    }

    /// Maintainer, 2026-12-21: Dump Results' **Write equation** opens Kvim
    /// on the left and the live preview on the right, still on Dump
    /// Results; **Save and go back** saves a `.tex` dataset that compiles
    /// on its own and returns to the datasets with it selected; its preview
    /// typesets it, and **Edit equation** reopens it, saving into the same
    /// file. Headless, by real clicks, at desktop and phone width.
    #[test]
    fn write_equation_saves_a_tex_dataset_and_goes_back() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let mut s = CraftReportState::default();
        assert!(s.create(&root, "Loop", Preset::ScientificJournal).is_some(), "{}", s.message);
        let slug = s.open.clone().expect("open");
        s.stage = Stage::Dump;
        let ctx = egui::Context::default();
        theme::GuiTheme::default().apply(&ctx);
        theme::apply_type_scale(&ctx);
        theme::install_fonts(&ctx);
        let mut shots = super::super::headless_shot::Shooter::default();
        let draw = |shots: &mut super::super::headless_shot::Shooter, s: &mut CraftReportState, size: egui::Vec2, events: Vec<egui::Event>| {
            shots.frame_with_events(&ctx, size, events, |ui| {
                let _ = s.ui(ui, Some(&root), None);
            })
        };
        let texts = |out: &egui::FullOutput| -> Vec<(String, egui::Rect)> {
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((t.galley.job.text.clone(), t.galley.rect.translate(t.pos.to_vec2()))),
                    _ => None,
                })
                .collect()
        };
        let click = |shots: &mut super::super::headless_shot::Shooter, s: &mut CraftReportState, size: egui::Vec2, label: &str| {
            let out = draw(shots, s, size, Vec::new());
            let at = texts(&out).into_iter().find(|(t, _)| t == label).map(|(_, r)| r.center()).unwrap_or_else(|| panic!("{label} shown"));
            for pressed in [true, false] {
                let _ = draw(shots, s, size, vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::default() },
                ]);
            }
        };
        // Settle the preview's worker, then draw once more with the pictures.
        let settle = |shots: &mut super::super::headless_shot::Shooter, s: &mut CraftReportState, size: egui::Vec2| {
            let mut out = draw(shots, s, size, Vec::new());
            for _ in 0..400 {
                let busy = s.equation.as_ref().map(|e| e.preview.busy()).unwrap_or(false) || s.tex_preview.busy();
                if !busy {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
                out = draw(shots, s, size, Vec::new());
            }
            draw(shots, s, size, Vec::new());
            out = draw(shots, s, size, Vec::new());
            out
        };
        let wide = egui::vec2(1200.0, 900.0);
        click(&mut shots, &mut s, wide, "Write equation");
        assert!(s.equation.is_some(), "the editor opens");
        assert_eq!(s.stage, Stage::Dump, "still on Dump Results");
        let body = "The energy balance on the loop, with $\\dot m$ the mass flow:\n\n$$\\dot m c_p \\Delta T = Q \\quad\\Rightarrow\\quad \\Delta T = \\frac{Q}{\\dot m c_p}$$\n\nso in one dimension $\\frac{\\partial T}{\\partial t} = \\alpha \\nabla^2 T$.";
        s.equation.as_mut().expect("draft").kvim.load_text(body);
        for size in [wide, egui::vec2(400.0, 900.0)] {
            let out = settle(&mut shots, &mut s, size);
            let shown = texts(&out);
            assert!(shown.iter().any(|(t, _)| t == "Save and go back"), "{shown:?}");
            assert!(shown.iter().any(|(t, _)| t == "Preview"));
            assert!(shown.iter().any(|(t, _)| t.contains("Typst and MiTeX")), "the credit is on the page");
            assert!(shown.iter().any(|(t, _)| t.contains("Dump")), "the stage tabs stay: {shown:?}");
            let (pictures, errors) = s.equation.as_ref().expect("draft").preview.drawn();
            assert_eq!((pictures, errors.len()), (3, 0), "three typeset paragraphs: {errors:?}");
            if let Ok(dir) = std::env::var("KOVAN_SHOT_DIR") {
                shots.save(&ctx, out, size, egui::Color32::from_gray(30), &std::path::Path::new(&dir).join(format!("craft-write-equation-{}.png", size.x)));
            }
        }
        s.equation.as_mut().expect("draft").name = "Energy balance".into();
        click(&mut shots, &mut s, wide, "Save and go back");
        assert!(s.message.is_empty(), "{}", s.message);
        assert!(s.equation.is_none(), "back to the datasets");
        let id = s.dataset.clone().expect("the new equation is selected");
        let r = s.report.clone().expect("open");
        assert_eq!(r.get(&id).map(|i| i.heading.as_str()), Some("Energy balance"));
        assert_eq!(r.get(&id).and_then(|i| i.fields.file.clone()).as_deref(), Some("data/energy-balance.tex"));
        let tex = store::read_dataset(&root, &slug, "data/energy-balance.tex").expect("tex");
        assert!(tex.starts_with("% Written in KOVAN") && tex.contains("\\documentclass[varwidth=40em,border=10pt]{standalone}"), "{tex}");
        assert_eq!(report::equation_body(&tex), body);
        // Its preview typesets it; Edit equation reopens it.
        let out = settle(&mut shots, &mut s, wide);
        assert_eq!(s.tex_preview.drawn().0, 3, "the dataset's preview typesets it");
        if let Ok(dir) = std::env::var("KOVAN_SHOT_DIR") {
            shots.save(&ctx, out, wide, egui::Color32::from_gray(30), &std::path::Path::new(&dir).join("craft-equation-dataset.png"));
        }
        click(&mut shots, &mut s, wide, "Edit equation");
        let draft = s.equation.as_mut().expect("reopened");
        assert_eq!(draft.id.as_deref(), Some(id.as_str()));
        assert_eq!(draft.kvim.text().trim_end(), body);
        draft.kvim.load_text("$$a = b$$");
        click(&mut shots, &mut s, wide, "Save and go back");
        assert!(s.message.is_empty(), "{}", s.message);
        assert_eq!(store::read_equation_body(&root, &slug, "data/energy-balance.tex").expect("body"), "$$a = b$$", "the same file");
        assert_eq!(s.report.as_ref().expect("open").of_role(Role::Dataset).len(), 1, "no second dataset");
    }

    /// Maintainer, 2026-12-17: every report on All Reports has its own
    /// Delete. Headless, by real clicks: two reports listed, one Delete
    /// each; clicking one report's Delete asks first and deletes nothing;
    /// Cancel keeps it; Delete then removes that report's folder, closes it
    /// (it was open), and leaves the other report.
    #[test]
    fn each_listed_report_has_its_own_delete_that_asks_first() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let mut s = CraftReportState::default();
        assert!(s.create(&root, "Alpha loop", Preset::ScientificJournal).is_some(), "{}", s.message);
        assert!(s.create(&root, "Beta loop", Preset::ScientificJournal).is_some(), "{}", s.message);
        let beta = s.open.clone().expect("Beta is open");
        s.go_home();
        let ctx = egui::Context::default();
        theme::GuiTheme::default().apply(&ctx);
        theme::apply_type_scale(&ctx);
        let size = egui::vec2(1000.0, 900.0);
        let mut shots = super::super::headless_shot::Shooter::default();
        let draw = |shots: &mut super::super::headless_shot::Shooter, s: &mut CraftReportState, events: Vec<egui::Event>| {
            shots.frame_with_events(&ctx, size, events, |ui| {
                let _ = s.ui(ui, Some(&root), None);
            })
        };
        // Every text drawn, with its box.
        let texts = |out: &egui::FullOutput| -> Vec<(String, egui::Rect)> {
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((t.galley.job.text.clone(), t.galley.rect.translate(t.pos.to_vec2()))),
                    _ => None,
                })
                .collect()
        };
        let click = |pos: egui::Pos2, pressed: bool| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::default() },
            ]
        };
        let mut out = draw(&mut shots, &mut s, Vec::new());
        for _ in 0..2 {
            out = draw(&mut shots, &mut s, Vec::new());
        }
        let shown = texts(&out);
        let glyph = theme::Icon::Delete.glyph();
        let deletes: Vec<egui::Rect> = shown.iter().filter(|(t, _)| t == glyph).map(|(_, r)| *r).collect();
        assert_eq!(deletes.len(), 2, "one Delete per report: {shown:?}");
        let beta_title = shown.iter().find(|(t, _)| t == "Beta loop").map(|(_, r)| *r).expect("Beta listed");
        let target = deletes.iter().min_by(|a, b| (a.center().y - beta_title.center().y).abs().total_cmp(&(b.center().y - beta_title.center().y).abs())).copied().expect("a Delete");
        let _ = draw(&mut shots, &mut s, click(target.center(), true));
        let _ = draw(&mut shots, &mut s, click(target.center(), false));
        let out = draw(&mut shots, &mut s, Vec::new());
        assert_eq!(s.confirm_report_delete.as_deref(), Some(beta.as_str()), "asks first");
        assert!(texts(&out).iter().any(|(t, _)| t == "Delete the report \"Beta loop\"?"));
        assert!(store::report_dir(&root, &beta).is_dir(), "nothing deleted before the answer");
        if let Ok(dir) = std::env::var("KOVAN_SHOT_DIR") {
            shots.save(&ctx, out.clone(), size, egui::Color32::from_gray(30), &std::path::Path::new(&dir).join("craft-report-delete-confirm.png"));
        }
        // The confirmation's buttons: Cancel, then ask again and Delete.
        let button = |out: &egui::FullOutput, label: &str| texts(out).into_iter().filter(|(t, _)| t == label).map(|(_, r)| r).last().expect(label);
        let cancel = button(&out, "Cancel");
        let _ = draw(&mut shots, &mut s, click(cancel.center(), true));
        let _ = draw(&mut shots, &mut s, click(cancel.center(), false));
        assert!(s.confirm_report_delete.is_none() && store::report_dir(&root, &beta).is_dir(), "Cancel keeps it");
        s.confirm_report_delete = Some(beta.clone());
        let _ = draw(&mut shots, &mut s, Vec::new());
        let out = draw(&mut shots, &mut s, Vec::new());
        let delete = button(&out, "Delete");
        let _ = draw(&mut shots, &mut s, click(delete.center(), true));
        let _ = draw(&mut shots, &mut s, click(delete.center(), false));
        assert!(s.message.is_empty(), "{}", s.message);
        assert!(!store::report_dir(&root, &beta).exists(), "the folder is gone");
        assert!(s.open.is_none() && s.report.is_none(), "the open report was closed");
        let left: Vec<String> = store::list(&root).into_iter().map(|e| e.title).collect();
        assert_eq!(left, vec!["Alpha loop".to_string()]);
    }

    /// #2136: Export graph as PNG writes the graph's part of the window's
    /// screenshot, at the screen's pixel density, to the file the dialog
    /// chose, and nothing else: the report is unchanged.
    #[test]
    fn a_graph_is_exported_from_the_screenshot() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let mut s = CraftReportState::default();
        assert!(s.create(&root, "Loop", Preset::ScientificJournal).is_some(), "{}", s.message);
        let csv = d.path().join("flow.csv");
        std::fs::write(&csv, "t,m\n0,1\n1,2\n").expect("csv");
        s.import_result(&root, &csv);
        s.stage = Stage::Dump;
        let slug = s.open.clone().expect("open");
        let before = store::report_text(&root, &slug).expect("text");
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(2.0);
        let size = egui::vec2(1000.0, 1400.0);
        let input = |events: Vec<egui::Event>| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let frame = |s: &mut CraftReportState, events: Vec<egui::Event>| {
            ctx.run_ui(input(events), |ui| {
                let _ = s.ui(ui, Some(&root), None);
                s.graph_export_step(ui.ctx());
            })
        };
        // The pixel density applies from the next frame.
        let _ = frame(&mut s, Vec::new());
        let _ = frame(&mut s, Vec::new());
        assert_eq!(ctx.pixels_per_point(), 2.0);
        let rect = s.graph_rect.expect("the graph is drawn");
        assert!(rect.width() < size.x, "{rect:?}");
        let out = d.path().join("graph.png");
        s.save_graph(&out);
        let asked = frame(&mut s, Vec::new());
        let screenshot_asked = asked.viewport_output.values().any(|v| v.commands.iter().any(|c| matches!(c, egui::ViewportCommand::Screenshot(_))));
        assert!(screenshot_asked && !out.exists());
        // The screenshot arrives: white, with the graph's area red.
        let px = [(size.x * 2.0) as usize, (size.y * 2.0) as usize];
        let mut shot = egui::ColorImage::filled(px, egui::Color32::WHITE);
        for y in (rect.top() * 2.0) as usize..(rect.bottom() * 2.0) as usize {
            for x in (rect.left() * 2.0) as usize..(rect.right() * 2.0) as usize {
                shot.pixels[y * px[0] + x] = egui::Color32::RED;
            }
        }
        let event = egui::Event::Screenshot { viewport_id: egui::ViewportId::ROOT, user_data: egui::UserData::new(GRAPH_SHOT), image: std::sync::Arc::new(shot) };
        let _ = frame(&mut s, vec![event]);
        assert!(s.pending_graph.is_none(), "{}", s.message);
        let img = image::open(&out).expect("a PNG").to_rgba8();
        assert_eq!((img.width(), img.height()), ((rect.width() * 2.0).round() as u32, (rect.height() * 2.0).round() as u32));
        assert!(img.pixels().all(|p| p.0 == [255, 0, 0, 255]), "only the graph");
        assert_eq!(store::report_text(&root, &slug).expect("text"), before, "the report is not changed");
        let small = egui::ColorImage::filled([100, 100], egui::Color32::WHITE);
        assert!(graph_png(&small, rect, 2.0).is_err(), "a graph partly off screen is refused, not cut");
    }

    /// #2136 (maintainer acceptance, 2026-12-17): a CSV's graph starts with
    /// no series and asks for one; only what the researcher picks is
    /// plotted; a saved choice comes back as saved; the CSV never changes.
    #[test]
    fn a_new_csv_graph_waits_for_the_researcher_to_choose_a_series() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let mut s = CraftReportState::default();
        assert!(s.create(&root, "Loop", Preset::ScientificJournal).is_some(), "{}", s.message);
        let csv = d.path().join("loop.csv");
        let text = "t (s),T (K),p (Pa),flow (kg/s)\n0,300,1e5,0.1\n1,305,2e5,0.2\n2,311,3e5,0.3\n";
        std::fs::write(&csv, text).expect("csv");
        s.import_result(&root, &csv);
        s.stage = Stage::Dump;
        let slug = s.open.clone().expect("open");
        let id = s.dataset.clone().expect("the import selects it");
        let ctx = egui::Context::default();
        theme::GuiTheme::default().apply(&ctx);
        theme::apply_type_scale(&ctx);
        let size = egui::vec2(1000.0, 1400.0);
        let mut shots = super::super::headless_shot::Shooter::default();
        let draw = |s: &mut CraftReportState, shots: &mut super::super::headless_shot::Shooter| {
            let mut out = None;
            for _ in 0..3 {
                out = Some(shots.frame(&ctx, size, |ui| {
                    let _ = s.ui(ui, Some(&root), None);
                }));
            }
            out.expect("a frame")
        };
        let texts = |out: &egui::FullOutput| -> Vec<String> {
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
                    _ => None,
                })
                .collect()
        };
        // First visit: Graph view, nothing plotted, the prompt shown, and
        // the series controls there to start from.
        let out = draw(&mut s, &mut shots);
        if let Ok(dir) = std::env::var("KOVAN_SHOT_DIR") {
            shots.save(&ctx, out.clone(), size, egui::Color32::from_gray(30), &std::path::Path::new(&dir).join("craft-graph-no-series.png"));
        }
        let (h, rows) = report::csv_table(text);
        let p = s.preview.as_ref().map(|(_, p)| p.clone()).expect("preview");
        assert_eq!(p.mode, PreviewMode::Graph);
        assert!(no_series_chosen(&p) && series(&h, &rows, &p).is_empty(), "no automatic series");
        let shown = texts(&out);
        assert!(shown.iter().any(|t| t == ADD_SERIES_PROMPT), "the prompt is shown: {shown:?}");
        assert!(shown.iter().any(|t| t == "+ Add series") && shown.iter().any(|t| t == "flow (kg/s)"), "the series controls are there");
        // "+ Add series" from nothing gives one series, the first two
        // columns, not every column.
        let added = { let mut q = p.clone(); q.series = explicit_series(&h, &q); q.series.push(next_series(&h, &q.series)); q };
        assert_eq!(series(&h, &rows, &added).len(), 1);
        assert_eq!((added.series[0].x_column, added.series[0].y_column), (0, 1));
        // Ticking one plain column plots that column only; the split
        // buttons start from it.
        let chosen = Preview { y_columns: vec![3], ..p.clone() };
        let plotted = series(&h, &rows, &chosen);
        assert_eq!(plotted.len(), 1);
        assert_eq!(plotted[0].0, "flow (kg/s)");
        assert_eq!(split_y_column(&h, &chosen), 3);
        assert_eq!(split_y_column(&h, &p), 1);
        // Saved, then the dataset opened afresh: the choice comes back.
        s.run(&root, ReportCommand::SetPreview { doc: s.doc(), id: id.clone(), preview: chosen.clone(), now: now() });
        assert!(s.message.is_empty(), "{}", s.message);
        s.preview = None;
        let out = draw(&mut s, &mut shots);
        let back = s.preview.as_ref().map(|(_, p)| p.clone()).expect("preview");
        assert_eq!(back, chosen, "the saved graph is restored, not reset");
        assert!(!texts(&out).iter().any(|t| t == ADD_SERIES_PROMPT));
        assert_eq!(store::read_dataset(&root, &slug, "data/loop.csv").expect("csv"), text, "the CSV is untouched");
    }

    /// #2136: series like a spreadsheet chart's: the plain columns a
    /// preview shows are written out before a series is added, the next
    /// series takes the next pair of columns, and a preview with series
    /// plots those (paired columns, a row range, a label column).
    #[test]
    fn a_preview_plots_its_own_series() {
        let (h, rows) = report::csv_table("t1,T1,t2,T2,run\n0,10,0,20,a\n1,11,5,25,b\n");
        let mut p = Preview { x_column: 0, y_columns: vec![1], ..Preview::default() };
        let plain = series(&h, &rows, &p);
        p.series = explicit_series(&h, &p);
        assert_eq!(series(&h, &rows, &p), plain, "writing them out changes nothing");
        let next = next_series(&h, &p.series);
        assert_eq!((next.x_column, next.y_column, next.name.as_str()), (2, 3, "T2"));
        p.series.push(next);
        p.series.push(report::Series { name: String::new(), x_column: 0, y_column: 1, group_column: Some(4), group_value: Some("b".into()), ..report::Series::default() });
        let drawn = series(&h, &rows, &p);
        assert_eq!(drawn[1], ("T2".to_string(), vec![(0.0, 20.0), (5.0, 25.0)]));
        assert_eq!(drawn[2], ("T1".to_string(), vec![(1.0, 11.0)]), "an unnamed series takes its y header");
        assert_eq!(next_series(&h, &p.series[1..2]).x_column, 0, "past the last pair: the first columns");
    }

    /// #2136: axis labels are short enough to fit beside the plot (they
    /// were cut: 316.000 read as "16.000").
    #[test]
    fn axis_labels_are_short() {
        assert_eq!(tick(316.0, false), "316");
        assert_eq!(tick(300.4, false), "300.4");
        assert_eq!(tick(0.0, false), "0");
        assert_eq!(tick(0.012346, false), "0.01235");
        assert_eq!(tick(-2.5, false), "-2.5");
        assert_eq!(tick(1.5e7, false), "1.500e7");
        assert_eq!(tick(2.0, true), "1e2.0");
    }

    /// #2136: files dropped on a report's Dump Results: CSVs and PNGs
    /// become the report's datasets, the same bytes twice once; a PDF
    /// still goes to the library's import queue. On another stage a CSV
    /// is not taken.
    #[test]
    fn results_dropped_on_dump_results_join_the_report() {
        use super::super::{DigitiseApp, View};
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        let root = app.home.root().cloned().expect("root");
        assert!(app.craft.create(&root, "Loop", Preset::ScientificJournal).is_some());
        app.view = View::CraftReport;
        let files = tempfile::tempdir().expect("tempdir");
        let csv = files.path().join("flow.csv");
        std::fs::write(&csv, "t,m\n0,1\n").expect("csv");
        let png = files.path().join("photo.png");
        image::RgbImage::from_pixel(4, 3, image::Rgb([9, 9, 9])).save(&png).expect("png");
        let copy = files.path().join("photo copy.png");
        std::fs::copy(&png, &copy).expect("copy");
        let pdf = files.path().join("paper.pdf");
        std::fs::write(&pdf, b"%PDF-1.4").expect("pdf");
        app.craft.stage = Stage::Narrative;
        app.accept_dropped(std::slice::from_ref(&csv));
        let datasets = |app: &DigitiseApp| app.craft.report.as_ref().map(|r| r.of_role(Role::Dataset).len()).unwrap_or(0);
        assert_eq!(datasets(&app), 0, "only Dump Results takes results");
        assert_eq!(app.drops.len(), 0, "and a CSV is no PDF");
        app.craft.stage = Stage::Dump;
        app.accept_dropped(&[csv.clone(), png.clone(), copy, pdf]);
        assert_eq!(datasets(&app), 2, "{}", app.craft.message);
        assert_eq!(app.drops.len(), 1, "the PDF is queued for the library");
        let r = app.craft.report.clone().expect("open");
        let id = app.craft.dataset.clone().expect("selected");
        assert_eq!(r.get(&id).and_then(|i| i.fields.file.clone()).as_deref(), Some("data/photo.png"), "the duplicate selects the first");
        // The PNG draws, decoded, headless.
        let ctx = egui::Context::default();
        let _ = ctx.run_ui(Default::default(), |ui| {
            let _ = app.craft.ui(ui, Some(&root), None);
        });
        assert!(matches!(app.craft.image.as_ref(), Some((i, Ok(t))) if *i == id && t.size() == [4, 3]));
    }

    #[test]
    fn every_stage_draws_headless() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = match KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false) {
            Ok(r) => r,
            Err(e) => panic!("{e:?}"),
        };
        let index = KnowledgeIndex::rebuild(&root);
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        for preset in Preset::ALL {
            let mut s = CraftReportState::default();
            assert!(s.create(&root, "TUAS validation", preset).is_some(), "{}", s.message);
            let r = s.report.clone().expect("open");
            let q = report::wizard(preset, Section::Narrative);
            assert!(q.iter().all(|q| r.wizard_node(q).is_some()), "{preset:?}");
            let csv = d.path().join("flow.csv");
            std::fs::write(&csv, "t,m\n0,1\n1,2\n").expect("csv");
            s.import_result(&root, &csv);
            assert!(s.dataset.is_some(), "{}", s.message);
            for stage in Stage::ALL {
                s.stage = stage;
                s.selected = r.roots(Section::Narrative).first().map(|n| n.id.clone());
                let _ = ctx.run_ui(Default::default(), |ui| {
                        let _ = s.ui(ui, Some(&root), Some(&index));
                });
            }
            s.headlines_only = true;
            s.stage = Stage::Narrative;
            let _ = ctx.run_ui(Default::default(), |ui| {
                    let _ = s.ui(ui, Some(&root), Some(&index));
            });
        }
        let peer = d.path().join("peer");
        std::fs::create_dir_all(&peer).expect("dir");
        let mut s = CraftReportState::default();
        s.open_peer_folder(&peer);
        assert!(s.peer_active() && peer.join(PEER_REVIEW_DOC).is_file(), "{}", s.message);
        for step in [0u8, 1] {
            s.peer_step = step;
            let _ = ctx.run_ui(Default::default(), |ui| {
                let _ = s.peer_window(ui.ctx(), 3);
            });
        }
        assert_eq!(s.peer_page, 3, "the PDF page comes from the reader");
        let mut entry = CraftReportState::default();
        let _ = ctx.run_ui(Default::default(), |ui| {
                let _ = entry.ui(ui, Some(&root), Some(&index));
                let _ = entry.ui(ui, None, None);
                let _ = entry.peer_review_page(ui, Some(&root));
                let _ = entry.peer_review_page(ui, None);
        });
        // #2125: Home shows All Reports and keeps the report open behind it.
        let mut s = CraftReportState::default();
        let slug = s.create(&root, "Kept open", Preset::ScientificJournal).expect("create");
        assert!(s.editing());
        s.go_home();
        assert!(!s.editing() && s.open.as_deref() == Some(slug.as_str()) && s.report.is_some());
        let _ = ctx.run_ui(Default::default(), |ui| {
            let _ = s.ui(ui, Some(&root), Some(&index));
        });
        s.open_report(&root, &slug);
        assert!(s.editing(), "opening a report leaves Home");
    }
}
