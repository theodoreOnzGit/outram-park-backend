//! The Wiki/collection home (op-9vo6.8, GitHub issue #35 §8): what a user
//! lands on after opening a root, in place of the PDF reader.
//!
//! Deliberately a plain hierarchical browser, not the interactive mindmap —
//! §45 lists "fancy mindmap physics before the underlying model works" as
//! an explicit non-goal, and `op-9vo6.21` builds the mindmap on top of this
//! same [`KnowledgeIndex`] later. This screen only ever shows one
//! collection's direct children plus its directly classified papers
//! ([`KnowledgeIndex::children_of`]/[`papers_in`](KnowledgeIndex::papers_in)
//! are one level deep by construction), which is what keeps §8's own
//! constraint — "must not render thousands of paper nodes at root level" —
//! true regardless of library size.
//!
//! Also hosts the "+ Ingest Literature…" flow (op-9vo6.9, §22-23): the
//! automatic-detection/classification-prompt UI over [`crate::ingest`]'s
//! `preview`/`ingest` functions. It lives here rather than a separate view
//! because §22 frames ingestion as something launched *from* the Wiki, not
//! a standalone tab (§25: "Digitisers are contextual tools launched from
//! Research" — same idea, applied to ingestion).
//!
//! # No private copy of the knowledge state (op-dkll)
//!
//! This module used to own its own [`KnowledgeIndex`], reloaded on
//! construction and refreshed after every ingest/classify — a second,
//! independent database from Mindmap's own per-frame reload, per GH issue
//! #35's 2026-09-01 checkpoint (§8: "Wiki and Mindmap should not behave as
//! independent databases... avoid separately loading stale caches in
//! different views when a single application-level state can provide
//! consistency"). [`WikiState`] now takes the index as a `&KnowledgeIndex`
//! parameter on every call instead of owning one — [`WikiAction::OpenPaper`]
//! (a successful ingest) is how it tells `DigitiseApp` a shared rebuild is
//! due; `DigitiseApp` owns the single rebuild, not this module. A successful
//! **sort** rebuilds the same way, but through `DigitiseApp::sort_form_ui`
//! rather than a `WikiAction`, because since 2026-09-22 that dialog is drawn
//! app-wide (the Mindmap and the PDF reader open it too) and so is not the
//! Wiki page's to report on.

use crate::entity::EntityFiles as _;
use eframe::egui::{self, Color32};

use crate::entity::{Access, Classification, EntityConfig};
use crate::index::KnowledgeIndex;
use crate::ingest::{self, IngestChoice, IngestPreview};
use crate::root::KovanRoot;

/// A pending "+ Ingest Literature…" flow: a PDF has been picked and
/// previewed; the user is filling in SOURCE/TOPICS/PROJECTS before
/// confirming.
struct IngestFlow {
    preview: IngestPreview,
    citekey: String,
    access: Access,
    /// The tier and repository to store the PDF in (#458); reset to the
    /// default of the tier `access` implies whenever it stops being a valid
    /// choice ([`ingest::target_choices`]).
    target: Option<crate::corpus_tiers::RepoRef>,
    /// `Some` when the PDF is a printed web page, cited by its address
    /// (#2144); `None` for literature, cited from the PDF's metadata.
    web: Option<ingest::WebPage>,
    message: String,
}

impl IngestFlow {
    /// Tick or untick "This PDF is a printed web page": ticking starts the
    /// citation from the PDF's title, accessed today.
    fn set_web_page(&mut self, on: bool, today: &str) {
        self.web = match on {
            true => Some(ingest::WebPage {
                title: self.preview.title.clone(),
                accessed: today.to_string(),
                ..ingest::WebPage::default()
            }),
            false => None,
        };
    }

    /// The ingest's preview, cited as the web page when one is set.
    ///
    /// # Errors
    /// The web page's first field that cannot be cited.
    fn preview_to_ingest(&self) -> Result<IngestPreview, String> {
        let mut preview = self.preview.clone();
        if let Some(page) = &self.web {
            match ingest::cite_as_web_page(&mut preview, page) {
                Ok(()) => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(preview)
    }

    fn new(preview: IngestPreview) -> Self {
        let citekey = preview.suggested_citekey.clone();
        let message = if preview.already_exists {
            format!("a paper with citekey {citekey:?} already exists — choose a different citekey")
        } else {
            String::new()
        };
        Self {
            preview,
            citekey,
            access: Access::Restricted,
            target: None,
            web: None,
            message,
        }
    }
}

/// A pending "sort this paper" flow (op-j3ib, GH issue #35's 2026-09-01
/// 05:33 "if i right click the literature, i want to be able to sort it") —
/// ~~opened by right-clicking a paper link~~ opened from "Reclassify…" on a
/// citation in a concept's right-click menu (papers stopped being rows on
/// 2026-09-22, #245), prefilled from its current classification.
struct ClassifyFlow {
    citekey: String,
    /// The topics chosen so far, as classification paths.
    topics: Vec<String>,
    /// The projects chosen so far, as classification paths.
    projects: Vec<String>,
    /// What is typed in each fuzzy picker (#272).
    topic_query: String,
    project_query: String,
    message: String,
}

impl ClassifyFlow {
    fn new(citekey: String, index: &KnowledgeIndex) -> Self {
        let (topics, projects) = index
            .papers
            .iter()
            .find(|p| p.citekey == citekey)
            .map(|p| (p.topics.clone(), p.projects.clone()))
            .unwrap_or_default();
        Self {
            citekey,
            // `unsorted` is the *absence* of a classification, not one of
            // them (`entity::UNSORTED`) — showing it as a chosen topic would
            // invite keeping it alongside a real one.
            topics: topics
                .into_iter()
                .filter(|t| t != crate::entity::UNSORTED)
                .collect(),
            projects,
            topic_query: String::new(),
            project_query: String::new(),
            message: String::new(),
        }
    }
}

/// One picker section of the sort dialog: the chosen paths as removable
/// chips, then a fuzzy search over what exists, then — only when the query
/// names something genuinely new — an explicit "create" entry.
///
/// The create entry is deliberately a **separate, labelled** button rather
/// than an implicit accept-what-you-typed: the old free-text field could not
/// tell "I mean the existing topic" from "I typo'd it", and silently created
/// near-duplicates.
fn picker_section(
    ui: &mut egui::Ui,
    label: &str,
    kind: crate::entity::EntityKind,
    chosen: &mut Vec<String>,
    query: &mut String,
    index: &KnowledgeIndex,
) {
    use crate::collection_picker::{rank, would_create};
    ui.strong(label);
    if chosen.is_empty() {
        ui.weak("none yet");
    } else {
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            for (n, path) in chosen.iter().enumerate() {
                if ui
                    .small_button(format!("{path}  \u{2715}"))
                    .on_hover_text("remove")
                    .clicked()
                {
                    remove = Some(n);
                }
            }
        });
        if let Some(n) = remove {
            chosen.remove(n);
        }
    }
    ui.add(
        egui::TextEdit::singleline(query)
            .hint_text("type to search\u{2026}")
            .desired_width(360.0),
    );
    for c in rank(index, kind, query, chosen) {
        if ui
            .small_button(format!("\u{1F4C1} {}", c.path))
            .on_hover_text(&c.name)
            .clicked()
        {
            chosen.push(c.path.clone());
            query.clear();
        }
    }
    if would_create(index, kind, query) {
        let new_path = query.trim().to_string();
        if ui
            .small_button(format!("\u{2795} create {new_path:?}"))
            .on_hover_text("this path does not exist yet \u{2014} it will be created")
            .clicked()
        {
            chosen.push(new_path);
            query.clear();
        }
    }
}

/// What the caller (`DigitiseApp`) should do after [`WikiState::ui`] returns.
pub enum WikiAction {
    /// A file picker for a PDF to ingest should open.
    RequestIngestDialog,
    /// A paper was clicked (or "Ingest & Open" just finished) — the caller
    /// should activate it (op-sr4n, GitHub issue #35's 2026-09-01 "unify
    /// root and active-paper context" comment). Ingesting also changes the
    /// shared knowledge state — the caller should refresh it here too, not
    /// only navigate.
    OpenPaper(String),
    /// A standard-corpus citation was opened, by corpus id (2026-09-30).
    OpenCorpusLiterature(String),
}

pub struct WikiState {
    /// The concept being shown, from the built-in corpus or the user's
    /// library (#249); `None` is the top, where the corpus root and the
    /// user's own top-level concepts are listed together.
    current: Option<crate::node_id::NodeId>,
    ingest_flow: Option<IngestFlow>,
    classify_flow: Option<ClassifyFlow>,
    /// Parsed bibliography for the citation lists (#245), re-read only when
    /// the file changes.
    bib: crate::mindmap::BibCache,
}

impl Default for WikiState {
    fn default() -> Self {
        Self {
            current: None,
            ingest_flow: None,
            classify_flow: None,
            bib: crate::mindmap::BibCache::default(),
        }
    }
}

impl WikiState {
    pub fn new() -> Self {
        Self::default()
    }

    /// The concept being shown (`None` is the top). Read by the app's
    /// back/forward history (#242).
    pub(crate) fn current(&self) -> Option<&crate::node_id::NodeId> {
        self.current.as_ref()
    }

    /// Show `concept`: how back/forward, and the Mindmap sharing its
    /// location with this view, move the Wiki (#242).
    pub(crate) fn set_current(&mut self, concept: Option<crate::node_id::NodeId>) {
        self.current = concept;
    }

    /// A PDF was picked (from the "+ Ingest Literature…" button's dialog) —
    /// run §22's automatic-detection preview and open the classification
    /// form. On failure (an unreadable PDF), returns the error message for
    /// the caller's own status line — there is no form to attach it to yet.
    pub fn begin_ingest(
        &mut self,
        root: &KovanRoot,
        pdf_path: &std::path::Path,
    ) -> Result<(), String> {
        let preview = ingest::preview(root, pdf_path).map_err(|e| e.to_string())?;
        self.ingest_flow = Some(IngestFlow::new(preview));
        Ok(())
    }

    /// Whether the ingest form is open: a preview awaits its classify step.
    pub(super) fn ingest_open(&self) -> bool {
        self.ingest_flow.is_some()
    }

    /// Draw the ingest form, if one is open. Returns the citekey the paper
    /// was ingested under, the frame ingestion succeeds — the caller
    /// activates it immediately (op-sr4n.2: "Ingest & Open" must actually
    /// open, not just refresh the index) and refreshes the shared knowledge
    /// state (op-dkll).
    pub(super) fn ingest_form(&mut self, ui: &mut egui::Ui, root: &KovanRoot) -> Option<String> {
        let Some(flow) = &mut self.ingest_flow else {
            return None;
        };
        let mut close = false;
        let mut confirmed = None;

        egui::Window::new("Ingest Literature")
            .collapsible(false)
            .resizable(false)
            // #281, the maintainer ingesting the NJOY manual: "the popup
            // boxes need to be in the centre".
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ui.ctx(), |ui| {
                ui.label(format!("Title: {}", flow.preview.title));
                if !flow.preview.authors.is_empty() {
                    ui.label(format!("Authors: {}", flow.preview.authors));
                }
                if let Some(year) = flow.preview.year {
                    ui.label(format!("Year: {year}"));
                }
                if let Some(doi) = &flow.preview.doi {
                    ui.label(format!("DOI: {doi}"));
                }
                // The duplicate guard (2026-09-30): a duplicate is refused by
                // `ingest`; a same-name file is only a warning.
                if let Some(dup) = &flow.preview.duplicate {
                    ui.colored_label(Color32::from_rgb(220, 90, 90), dup.to_string());
                }
                if let Some(clash) = &flow.preview.name_clash {
                    ui.colored_label(Color32::from_rgb(220, 170, 60), clash.to_string());
                }
                ui.separator();

                ui.horizontal(|ui| {
                    ui.label("Citekey:");
                    ui.text_edit_singleline(&mut flow.citekey);
                });

                ui.label("SOURCE");
                ui.radio_value(
                    &mut flow.access,
                    Access::Restricted,
                    "Restricted / proprietary",
                );
                ui.radio_value(&mut flow.access, Access::Open, "Open / redistributable");
                // Which repository (#458): a tier may hold several. The
                // choices follow the access, so a restricted document can
                // only be put in a proprietary repository.
                let choices = ingest::target_choices(root, flow.access);
                let valid = flow
                    .target
                    .as_ref()
                    .is_some_and(|t| choices.iter().any(|r| r.tier == t.tier && r.name == t.name));
                if !valid {
                    flow.target = ingest::default_target(root, flow.access);
                }
                let shown = flow
                    .target
                    .as_ref()
                    .and_then(|t| choices.iter().find(|r| r.name == t.name))
                    .map(|r| r.label())
                    .unwrap_or_else(|| "no repository available".to_string());
                egui::ComboBox::from_label("Repository")
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        for r in &choices {
                            let value = Some(crate::corpus_tiers::RepoRef {
                                tier: r.tier,
                                name: r.name.clone(),
                            });
                            ui.selectable_value(&mut flow.target, value, r.label());
                        }
                    });
                // #2144: a website is cited from its printed PDF, by its
                // address and the date it was read.
                ui.separator();
                let mut is_web = flow.web.is_some();
                if ui
                    .checkbox(&mut is_web, "This PDF is a printed web page")
                    .on_hover_text("Cite it as a website: its address, title, publisher and the date you read it")
                    .changed()
                {
                    let today = crate::digitiser::dataset::utc_now_iso8601();
                    flow.set_web_page(is_web, &today[..10]);
                }
                if let Some(web) = flow.web.as_mut() {
                    egui::Grid::new("ingest-web-page").num_columns(2).show(ui, |ui| {
                        ui.label("Address (URL)");
                        ui.add(egui::TextEdit::singleline(&mut web.url).hint_text("https://…").desired_width(320.0));
                        ui.end_row();
                        ui.label("Title");
                        ui.add(egui::TextEdit::singleline(&mut web.title).desired_width(320.0));
                        ui.end_row();
                        ui.label("Published by");
                        ui.add(egui::TextEdit::singleline(&mut web.author).hint_text("person or organisation (optional)").desired_width(320.0));
                        ui.end_row();
                        ui.label("Accessed");
                        ui.add(egui::TextEdit::singleline(&mut web.accessed).hint_text("YYYY-MM-DD").desired_width(120.0));
                        ui.end_row();
                        ui.label("Year");
                        ui.add(egui::TextEdit::singleline(&mut web.year).hint_text("year accessed if empty").desired_width(120.0));
                        ui.end_row();
                    });
                }
                // No topics or projects here (maintainer, 2026-09-22: too
                // much at ingest). The paper starts unsorted; classify it
                // later with Reclassify.

                if !flow.message.is_empty() {
                    ui.colored_label(Color32::from_rgb(220, 90, 90), &flow.message);
                }

                ui.horizontal(|ui| {
                    if ui.button("Ingest & Open").clicked() {
                        confirmed = Some(());
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });

        let mut opened = None;
        if let Some(()) = confirmed {
            let citekey = flow.citekey.clone();
            let choice = IngestChoice {
                citekey: citekey.clone(),
                access: flow.access,
                topics: Vec::new(),
                projects: Vec::new(),
                target: flow.target.clone(),
            };
            match flow.preview_to_ingest() {
                Ok(preview) => match ingest::ingest(root, &preview, choice) {
                    Ok(()) => {
                        opened = Some(citekey);
                        close = true;
                    }
                    Err(e) => flow.message = e.to_string(),
                },
                Err(e) => flow.message = e,
            }
        }
        if close {
            self.ingest_flow = None;
        }
        opened
    }

    /// Draw the "sort this paper" form, if one is open (op-j3ib). Persists
    /// straight to the paper's own `kovan.toml` via
    /// [`EntityConfig::load`]/[`EntityConfig::save`] — no new API, the same
    /// pair `ingest.rs`'s own paper-creation path uses. Leaving both fields
    /// empty puts the paper back in the Unsorted inbox (§7's
    /// `EntityConfig::validate` rejects an empty classification outright,
    /// so this is the friendly equivalent rather than surfacing that as an
    /// error) — same fallback ingestion itself already applies. Returns
    /// `true` the frame a reclassify actually succeeds, so the caller knows
    /// to refresh the shared knowledge state (op-dkll).
    pub(super) fn classify_form(
        &mut self,
        ui: &mut egui::Ui,
        root: &KovanRoot,
        index: &KnowledgeIndex,
    ) -> bool {
        let Some(flow) = &mut self.classify_flow else {
            return false;
        };
        let mut close = false;
        let mut save_clicked = false;

        egui::Window::new(format!("Sort {}", flow.citekey))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO) // #281
            .show(ui.ctx(), |ui| {
                picker_section(
                    ui,
                    "Topics",
                    crate::entity::EntityKind::Topic,
                    &mut flow.topics,
                    &mut flow.topic_query,
                    index,
                );
                ui.add_space(6.0);
                picker_section(
                    ui,
                    "Projects",
                    crate::entity::EntityKind::Project,
                    &mut flow.projects,
                    &mut flow.project_query,
                    index,
                );
                ui.add_space(4.0);
                ui.label(super::theme::supporting("Leave both empty to put it back in Unsorted."));

                if !flow.message.is_empty() {
                    ui.colored_label(Color32::from_rgb(220, 90, 90), &flow.message);
                }

                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        save_clicked = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });

        let mut changed = false;
        if save_clicked {
            let dir = root.paper_dir(&flow.citekey);
            let topics = flow.topics.clone();
            let projects = flow.projects.clone();
            // op-8aq6: create whatever topic/project entities don't exist
            // yet before writing a classification that names them — same
            // fix as ingestion's own, since this form writes the identical
            // kind of dangling-path classification if skipped.
            match crate::entity::ensure_classification_paths(root, &topics, &projects) {
                Ok(()) => {
                    let classification = if topics.is_empty() && projects.is_empty() {
                        Classification::unsorted()
                    } else {
                        Classification { topics, projects }
                    };
                    let result = EntityConfig::load(&dir).map(|mut config| {
                        config.classification = classification;
                        config
                    });
                    match result.and_then(|config| config.save(&dir)) {
                        Ok(()) => {
                            changed = true;
                            close = true;
                        }
                        Err(e) => flow.message = e.to_string(),
                    }
                }
                Err(e) => flow.message = e.to_string(),
            }
        }
        if close {
            self.classify_flow = None;
        }
        changed
    }

    /// Open the sort-a-paper flow for `citekey`, prefilled from its current
    /// classification.
    ///
    /// The Wiki owns the flow's state, but every view reaches it: the Wiki's
    /// own citation menu, the Mindmap's "Sort into…"
    /// ([`crate::mindmap::MindmapAction::SortPaper`]) and the PDF reader's
    /// "Sort & categorise" button. The dialog itself is drawn app-wide by
    /// `DigitiseApp::sort_form_ui`, so it appears on whichever tab asked.
    pub(super) fn open_sort_flow(&mut self, citekey: String, index: &KnowledgeIndex) {
        self.classify_flow = Some(ClassifyFlow::new(citekey, index));
    }

    /// Draw the Wiki browser against `index` (the shared `KnowledgeIndex`,
    /// op-dkll — this module no longer keeps its own copy). Returns `Some`
    /// when the caller should act: open a file picker, activate a paper, or
    /// refresh the shared knowledge state.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        root: &KovanRoot,
        index: &KnowledgeIndex,
    ) -> Option<WikiAction> {
        let mut action = None;

        // The ingest form and the sort form are both drawn by the app, over
        // every tab (`DigitiseApp::ingest_form_ui` / `sort_form_ui`): a sort
        // started from the Mindmap's "Sort into…" or the PDF reader's
        // "Sort & categorise" must show *there*, not only in the Wiki
        // (2026-09-22).

        ui.horizontal(|ui| {
            ui.heading(&root.config().library.name);
            if ui.button("+ Ingest Literature…").clicked() {
                action = Some(WikiAction::RequestIngestDialog);
            }
        });
        ui.separator();

        // Breadcrumb, through the runtime graph (corpus and library, #249).
        let index_opt = Some(index);
        ui.horizontal_wrapped(|ui| {
            super::navigation_style(ui);
            let mut go_to = None;
            if ui.link("Top").clicked() {
                go_to = Some(None);
            }
            if let Some(cur) = &self.current {
                for (id, title) in crate::runtime_graph::breadcrumb(index_opt, cur) {
                    ui.label(">");
                    if ui.link(title).clicked() {
                        go_to = Some(Some(id));
                    }
                }
            }
            if let Some(to) = go_to {
                self.current = to;
            }
        });
        ui.add_space(8.0);

        // Concepts only, as on the Mindmap (maintainer direction, 2026-09-22,
        // #245): papers are not rows. A concept's citations drop down on
        // hover and are actionable from its right-click menu. The concept
        // list comes from the runtime graph, which also supplies the
        // synthetic "Unsorted" concept at the top so an unclassified paper
        // never disappears (op-sr4n.4).
        let mut open_paper = None;
        let mut open_corpus: Option<String> = None;
        let mut classify_target = None;
        let entries = self.bib.entries(root).clone();
        let mut drill_into = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            let children = crate::runtime_graph::children(index_opt, self.current.as_ref());
            let here = self
                .current
                .as_ref()
                .map(|id| crate::runtime_graph::citations(index_opt, &entries, id))
                .unwrap_or_default();

            if self.current.is_none() && children.len() <= 1 {
                ui.weak("(your library has no topics or projects yet — use + Ingest Literature to get started)");
            }

            // The concept you are on: its own citations, as one hoverable,
            // right-clickable line.
            if !here.is_empty() {
                let title = self
                    .current
                    .as_ref()
                    .and_then(|id| crate::runtime_graph::concept(index_opt, id))
                    .map(|c| c.title)
                    .unwrap_or_default();
                let resp = ui
                    .add(
                        egui::Label::new(format!("\u{1F4C4} {} citation(s) here", here.len()))
                            .sense(egui::Sense::click()),
                    )
                    .on_hover_ui(|ui| crate::mindmap::citations_hover(ui, &title, &here));
                resp.context_menu(|ui| {
                    pick_citation(
                        ui,
                        &here,
                        &mut open_paper,
                        &mut open_corpus,
                        &mut classify_target,
                    );
                });
                ui.add_space(6.0);
            }

            for c in &children {
                use crate::runtime_graph::ConceptKind;
                let cites = crate::runtime_graph::citations(index_opt, &entries, &c.id);
                let icon = match c.kind {
                    ConceptKind::CorpusTopic => "\u{1F4DA}",
                    ConceptKind::Topic => "\u{1F4C1}",
                    ConceptKind::Project => "\u{1F4E6}",
                    ConceptKind::Unsorted => "\u{1F4E5}",
                    // A clock: this one is about WHEN, not what.
                    ConceptKind::Recent => "\u{1F551}",
                };
                let label = format!("{icon} {}", c.title);
                let mut text = format!("{label}   \u{1F4C4} {}", cites.len());
                if c.sub_concepts > 0 {
                    text.push_str(&format!("   \u{2937} {}", c.sub_concepts));
                }
                let resp = ui
                    .link(text)
                    .on_hover_ui(|ui| crate::mindmap::citations_hover(ui, &label, &cites));
                if resp.clicked() {
                    drill_into = Some(c.id.clone());
                }
                resp.context_menu(|ui| {
                    ui.strong(&label);
                    if c.kind == ConceptKind::CorpusTopic {
                        ui.weak("built-in corpus (read-only)");
                    }
                    ui.separator();
                    pick_citation(
                        ui,
                        &cites,
                        &mut open_paper,
                        &mut open_corpus,
                        &mut classify_target,
                    );
                    ui.separator();
                    if ui.button("Go here").clicked() {
                        drill_into = Some(c.id.clone());
                        ui.close();
                    }
                });
            }
        });
        if let Some(id) = drill_into {
            self.current = Some(id);
        }

        if let Some(citekey) = classify_target {
            self.classify_flow = Some(ClassifyFlow::new(citekey, index));
        }
        if let Some(citekey) = open_paper {
            action = Some(WikiAction::OpenPaper(citekey));
        }
        if let Some(id) = open_corpus {
            action = Some(WikiAction::OpenCorpusLiterature(id));
        }
        action
    }
}

/// A concept's citation menu on the Wiki: each citation opens the paper or
/// reclassifies it (the right-click-a-paper action from when papers were
/// rows, op-j3ib), writing the choice into `open` or `classify`.
fn pick_citation(
    ui: &mut egui::Ui,
    citations: &[crate::mindmap::Citation],
    open: &mut Option<String>,
    open_corpus: &mut Option<String>,
    classify: &mut Option<String>,
) {
    use crate::mindmap::{CitationAction, CitationPick};
    match crate::mindmap::citations_menu(ui, citations, &[CitationAction::Reclassify]) {
        Some(CitationPick::Open(k)) => *open = Some(k),
        Some(CitationPick::OpenCorpus(k)) => *open_corpus = Some(k),
        Some(CitationPick::Action(CitationAction::Reclassify, k)) => *classify = Some(k),
        Some(CitationPick::Action(CitationAction::LiteratureCard, _)) => {}
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Methodology (#2144): open the ingest form on a printed PDF, tick
    /// "This PDF is a printed web page", ingest with no address, then with
    /// one. Pass: ticking starts from the PDF's title, accessed today;
    /// without an address the ingest is refused with the reason and nothing
    /// is written; with one the library's `.bib` cites a `@misc` with the
    /// `url` and `urldate`; unticking returns to the PDF's own citation.
    /// Result 2026-12-18: passes.
    #[test]
    fn the_ingest_form_cites_a_printed_web_page() {
        use crate::root::RootConfig;
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        let pdf_path = dir.path().join("printed.pdf");
        {
            use lopdf::{dictionary, Document, Object};
            let mut doc = Document::with_version("1.5");
            let pages_id = doc.new_object_id();
            let page_id = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id });
            let pages = dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page_id)], "Count" => 1 };
            doc.objects.insert(pages_id, Object::Dictionary(pages));
            let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
            doc.trailer.set("Root", catalog_id);
            let info_id = doc.add_object(dictionary! { "Title" => Object::string_literal("Reactor Database") });
            doc.trailer.set("Info", info_id);
            doc.save(&pdf_path).unwrap();
        }
        let mut flow = IngestFlow::new(ingest::preview(&root, &pdf_path).unwrap());
        let own = flow.preview_to_ingest().unwrap();
        flow.set_web_page(true, "2026-12-18");
        let web = flow.web.clone().unwrap();
        assert_eq!((web.title.as_str(), web.accessed.as_str()), ("Reactor Database", "2026-12-18"));
        let err = flow.preview_to_ingest().unwrap_err();
        assert!(err.contains("address"), "{err}");
        if let Some(w) = flow.web.as_mut() {
            w.url = "https://example.org/reactors".into();
            w.author = "Example Agency".into();
        }
        let cited = flow.preview_to_ingest().unwrap();
        assert_eq!(cited.bib_entry.entry_type, "misc");
        assert_eq!(cited.bib_entry.fields["urldate"], "2026-12-18");
        let choice = IngestChoice { citekey: flow.citekey.clone(), access: Access::Open, topics: vec![], projects: vec![], target: None };
        ingest::ingest(&root, &cited, choice).unwrap();
        let bib = std::fs::read_to_string(root.bibliography_path()).unwrap();
        assert!(bib.contains("url = {https://example.org/reactors}"), "{bib}");
        flow.set_web_page(false, "2026-12-18");
        assert_eq!(flow.preview_to_ingest().unwrap().bib_entry, own.bib_entry);
    }
}
