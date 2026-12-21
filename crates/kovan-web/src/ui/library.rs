// SPDX-License-Identifier: AGPL-3.0-only
//! The research library page (#2133): open a library ZIP exported by
//! desktop kovan and read its concepts, papers and notes (step 2); ~~read-only~~
//! **CHANGED 2026-12-18 (step 3):** link and unlink concepts and papers on
//! the mind map, through the desktop's `ResearchCommand::Link`, and export
//! the edited library as a ZIP the desktop re-imports.
//!
//! The researcher's goal: read their library where desktop kovan is not
//! installed (a phone, a borrowed machine). What they need: the concept
//! tree, which papers each concept holds, a paper's notes, and the
//! mind-map links between them. Next action: choose a concept, then a
//! paper; link it; export. Nothing is uploaded: the ZIP is read and edited
//! in the tab, and the export is downloaded.
//!
//! Layout (mobile-first): the concept tree is a collapsible side panel,
//! folded under [`super::NARROW`]; the papers and notes fill the page.
//! Sizes come from `bugis::style`.
//!
//! GUI drawing: exempt from the reached-by-a-test rule; the logic it draws
//! is `crate::library`'s, tested there, and the page is checked by
//! `the_library_page_draws_empty_and_opened` (headless).

use std::sync::Arc;

use bugis::style::{self, type_scale};
use egui::RichText;
use kovan_core::entity::{Access, EntityKind};
use kovan_core::command::{LinkCommand, ResearchCommand};
use kovan_core::library::Paper;
use kovan_core::node_id::{EntryKind, Namespace, NodeId};

use crate::library::{LibraryLoader, LoadState, OpenedLibrary};

/// What the page shows in its main area.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Selected {
    /// Every paper.
    All,
    /// A topic or project and its papers.
    Concept { kind: EntityKind, path: String },
    /// One paper's notes.
    Paper(String),
}

/// The research library page. The host applies the theme (the page is
/// drawn beside the Code Review, which owns the theme selector).
pub struct LibraryView {
    loader: LibraryLoader,
    selected: Selected,
    panel_open: bool,
    panel_decided: bool,
    /// Commands chosen this frame, applied before the next one draws.
    pending: Vec<ResearchCommand>,
    /// The last edit's or export's outcome, shown under the top bar.
    message: Option<Result<String, String>>,
    /// The "Link to…" search text.
    link_filter: String,
    #[cfg(target_arch = "wasm32")]
    slot: bugis::web_demo::files::FileSlot,
    /// The browser's chooser is open: poll for its file (it arrives
    /// asynchronously, with no input event to draw a frame).
    #[cfg(target_arch = "wasm32")]
    picking: bool,
    #[cfg(not(target_arch = "wasm32"))]
    dialog: egui_file_dialog::FileDialog,
    #[cfg(not(target_arch = "wasm32"))]
    export_dialog: egui_file_dialog::FileDialog,
    /// The ZIP waiting for the save dialog's answer.
    #[cfg(not(target_arch = "wasm32"))]
    export_bytes: Option<Vec<u8>>,
}

impl Default for LibraryView {
    fn default() -> Self {
        Self::new()
    }
}

impl LibraryView {
    /// An empty page, waiting for a ZIP.
    pub fn new() -> Self {
        Self {
            loader: LibraryLoader::default(),
            selected: Selected::All,
            panel_open: true,
            panel_decided: false,
            pending: Vec::new(),
            message: None,
            link_filter: String::new(),
            #[cfg(target_arch = "wasm32")]
            slot: bugis::web_demo::files::FileSlot::default(),
            #[cfg(target_arch = "wasm32")]
            picking: false,
            #[cfg(not(target_arch = "wasm32"))]
            dialog: egui_file_dialog::FileDialog::new(),
            #[cfg(not(target_arch = "wasm32"))]
            export_dialog: egui_file_dialog::FileDialog::new(),
            #[cfg(not(target_arch = "wasm32"))]
            export_bytes: None,
        }
    }

    /// Open `bytes` as a library ZIP named `name` (the picker's result; a
    /// host or test can hand one in directly).
    pub fn open_bytes(&mut self, ctx: &egui::Context, name: String, bytes: Vec<u8>) {
        let ctx = ctx.clone();
        self.selected = Selected::All;
        self.message = None;
        self.loader.open(name, bytes, move || ctx.request_repaint());
    }

    fn pick(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            bugis::web_demo::files::pick_file(&self.slot);
            self.picking = true;
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.dialog.pick_file();
    }

    /// A picked file, when one has arrived.
    fn poll_picker(&mut self, ctx: &egui::Context) {
        #[cfg(target_arch = "wasm32")]
        if self.picking {
            // A cancelled chooser sends nothing; polling four times a second
            // costs nothing visible.
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(r) = self.slot.take() {
            self.picking = false;
            match r {
                Ok(f) => self.open_bytes(ctx, f.name, f.bytes),
                Err(e) => self.loader.fail("the chosen file".into(), e),
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.dialog.update(ctx);
            if let Some(path) = self.dialog.take_picked() {
                self.selected = Selected::All;
                let ctx = ctx.clone();
                self.loader.open_path(path, move || ctx.request_repaint());
            }
        }
    }

    /// Apply the commands chosen last frame, in order, keeping the last
    /// outcome to show.
    fn apply_pending(&mut self) {
        for cmd in std::mem::take(&mut self.pending) {
            let done = match &cmd {
                ResearchCommand::Link(LinkCommand::Add { .. }) => "Linked.",
                ResearchCommand::Link(LinkCommand::Remove { .. }) => "Link removed.",
                _ => "Done.",
            };
            self.message = Some(match self.loader.run(&cmd) {
                Ok(()) => Ok(format!("{done} Export ZIP to take the change to desktop kovan.")),
                Err(e) => Err(e),
            });
        }
    }

    /// Write the library as a ZIP: a download in the browser, a chosen file
    /// natively.
    fn export(&mut self, lib: &OpenedLibrary) {
        let bytes = match lib.export_zip(&kovan_core::interop::iso8601_utc(now_secs())) {
            Ok(b) => b,
            Err(e) => {
                self.message = Some(Err(format!("The ZIP could not be written: {e}")));
                return;
            }
        };
        #[cfg(target_arch = "wasm32")]
        {
            self.message = Some(match bugis::web_demo::files::save_file(&lib.export_name(), &bytes) {
                Ok(()) => Ok(format!("Downloaded {}. Import it in desktop kovan (Import ZIP).", lib.export_name())),
                Err(e) => Err(format!("The download failed: {e}")),
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.export_bytes = Some(bytes);
            self.export_dialog.config_mut().default_file_name = lib.export_name();
            self.export_dialog.save_file();
        }
    }

    /// Native: write the export where the save dialog says.
    #[cfg(not(target_arch = "wasm32"))]
    fn poll_export(&mut self, ctx: &egui::Context) {
        self.export_dialog.update(ctx);
        if let Some(path) = self.export_dialog.take_picked() {
            if let Some(bytes) = self.export_bytes.take() {
                self.message = Some(match bugis::web_demo::files::save_file(&path, &bytes) {
                    Ok(()) => Ok(format!("Wrote {}. Import it in desktop kovan (Import ZIP).", path.display())),
                    Err(e) => Err(format!("The ZIP could not be saved: {e}")),
                });
            }
        }
    }

    /// Draw the page.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.poll_picker(&ctx);
        #[cfg(not(target_arch = "wasm32"))]
        self.poll_export(&ctx);
        self.apply_pending();
        let narrow = ui.max_rect().width() < super::NARROW;
        if !self.panel_decided {
            self.panel_open = !narrow;
            self.panel_decided = true;
        }
        let state = self.loader.state();
        let lib = match &state {
            Some(LoadState::Ready(lib)) => Some(lib.clone()),
            _ => None,
        };
        egui::Panel::top("kw_lib_top").show(ui, |ui| self.top_bar(ui, state.as_ref(), lib.as_deref(), narrow));
        // On a phone the concept tree is a full-screen sheet, not a strip
        // beside the papers; choosing a concept folds it again.
        let sheet = narrow && self.panel_open && lib.is_some();
        if let (Some(lib), false) = (&lib, narrow) {
            let mut open = self.panel_open;
            let width = ui.max_rect().width();
            egui::Panel::left("kw_lib_side")
                .default_size((width * 0.85).min(340.0))
                .resizable(true)
                .show_collapsible(ui, &mut open, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.concept_tree(ui, lib, narrow));
                });
            self.panel_open = open;
        }
        egui::CentralPanel::default().show(ui, |ui| {
            style::reading_style(ui);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(type_scale::MAX_CONTENT_WIDTH));
                match &lib {
                    Some(lib) if sheet => self.concept_tree(ui, lib, narrow),
                    Some(lib) => self.main_area(ui, lib),
                    None => empty_page(ui, state.as_ref()),
                }
            });
        });
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, state: Option<&LoadState>, lib: Option<&OpenedLibrary>, narrow: bool) {
        style::navigation_style(ui);
        ui.horizontal_wrapped(|ui| {
            if lib.is_some() {
                let label = if self.panel_open { "Hide concepts" } else { "Concepts" };
                if ui.add(style::button(label)).on_hover_text("Show or fold the concept tree").clicked() {
                    self.panel_open = !self.panel_open;
                }
            }
            ui.label(style::page_heading("Research library"));
            let busy = matches!(state, Some(LoadState::Reading(_)));
            let open = ui
                .add_enabled(!busy, style::primary_button(ui, "Open library ZIP…"))
                .on_hover_text("A ZIP exported by desktop kovan. It is read in this tab; nothing is uploaded.");
            if open.clicked() {
                self.pick();
            }
            if let Some(lib) = lib {
                let label = if lib.edits == 0 { "Export ZIP…".to_string() } else { format!("Export ZIP ({})…", count(lib.edits, "edit")) };
                if ui
                    .add(style::button(label))
                    .on_hover_text("Download the library, with your edits, for desktop kovan's Import ZIP.")
                    .clicked()
                {
                    self.export(lib);
                }
            }
            if !narrow {
                if let Some(lib) = lib {
                    ui.label(style::metadata(format!(
                        "{} · {} · {} · exported {}",
                        lib.name,
                        count(lib.listing.collections.len(), "concept"),
                        count(lib.listing.papers.len(), "paper"),
                        lib.manifest.exported_at
                    )));
                }
            }
        });
        if let Some(LoadState::Failed { name, reason }) = state {
            ui.colored_label(ui.visuals().error_fg_color, RichText::new(format!("{name} could not be opened: {reason}")).size(type_scale::BODY));
        }
        match &self.message {
            Some(Ok(m)) => {
                ui.label(style::supporting(m.clone()));
            }
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().error_fg_color, RichText::new(e.clone()).size(type_scale::BODY));
            }
            None => {}
        }
    }

    fn concept_tree(&mut self, ui: &mut egui::Ui, lib: &OpenedLibrary, narrow: bool) {
        let mut chosen = None;
        if ui.selectable_label(self.selected == Selected::All, RichText::new(format!("All papers ({})", lib.listing.papers.len())).size(type_scale::BODY)).clicked() {
            chosen = Some(Selected::All);
        }
        for (kind, title) in [(EntityKind::Topic, "Topics"), (EntityKind::Project, "Projects")] {
            ui.add_space(8.0);
            ui.label(style::section_heading(title));
            if lib.listing.children("", kind).is_empty() {
                ui.label(style::supporting("None yet."));
            }
            tree_level(ui, lib, kind, "", &self.selected, &mut chosen);
        }
        if let Some(c) = chosen {
            self.selected = c;
            if narrow {
                self.panel_open = false;
            }
        }
    }

    fn main_area(&mut self, ui: &mut egui::Ui, lib: &Arc<OpenedLibrary>) {
        let mut chosen = None;
        match self.selected.clone() {
            Selected::All => {
                ui.label(style::section_heading("All papers"));
                paper_list(ui, lib.listing.papers.iter().collect(), &mut chosen);
            }
            Selected::Concept { kind, path } => {
                let name = lib.listing.collections.iter().find(|c| c.kind == kind && c.path == path).map_or(path.clone(), |c| c.name.clone());
                ui.label(style::section_heading(name));
                ui.label(style::metadata(format!("{} · {path}", kind_word(kind))));
                ui.add_space(6.0);
                let subs = lib.listing.children(&path, kind);
                if !subs.is_empty() {
                    ui.label(style::prominent("Sub-concepts"));
                    ui.horizontal_wrapped(|ui| {
                        for c in subs {
                            if ui.add(style::button(c.name.clone())).clicked() {
                                chosen = Some(Selected::Concept { kind, path: c.path.clone() });
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(style::prominent("Papers"));
                }
                paper_list(ui, lib.listing.papers_in(&path, kind), &mut chosen);
                ui.add_space(8.0);
                let me = NodeId::concept(Namespace::Library, &path);
                links_section(ui, lib, &me, &mut self.link_filter, &mut self.pending, &mut chosen);
            }
            Selected::Paper(key) => match lib.paper(&key) {
                Some(paper) => {
                    let me = NodeId::literature(Namespace::Library, &key);
                    links_section(ui, lib, &me, &mut self.link_filter, &mut self.pending, &mut chosen);
                    ui.add_space(8.0);
                    paper_page(ui, lib, paper, &mut chosen)
                }
                None => {
                    ui.label(style::supporting(format!("No paper {key} in this library.")));
                }
            },
        }
        if let Some(c) = chosen {
            if c != self.selected {
                self.link_filter.clear();
            }
            self.selected = c;
        }
    }
}

/// Seconds since 1970 UTC, for the export's `exported_at`.
fn now_secs() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        (js_sys::Date::now() / 1000.0) as u64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            Ok(d) => d.as_secs(),
            Err(_) => 0,
        }
    }
}

/// What a mind-map node is in this library, if it is here: a page to open
/// and the name to show.
fn page_of(lib: &OpenedLibrary, node: &NodeId) -> Option<(Selected, String)> {
    match node.kind {
        EntryKind::Concept => lib
            .listing
            .collections
            .iter()
            .find(|c| c.path == node.path)
            .map(|c| (Selected::Concept { kind: c.kind, path: c.path.clone() }, c.name.clone())),
        EntryKind::Literature => lib.paper(&node.path).map(|p| (Selected::Paper(p.citekey.clone()), p.citekey.clone())),
        // Standalone equations (2026-12-21) have no page in the browser yet.
        EntryKind::Equation => None,
        // Code items (gh:#2178) live in the implementation map, not the browser.
        EntryKind::Code => None,
    }
}

/// Every concept and paper the "Link to…" search can offer for `me`: not
/// `me`, not already linked, and matching `filter` (any case) in its name
/// or path. At most `limit`, concepts first, in listing order.
fn link_candidates(lib: &OpenedLibrary, me: &NodeId, linked: &[NodeId], filter: &str, limit: usize) -> Vec<(NodeId, String)> {
    let needle = filter.trim().to_lowercase();
    let hit = |s: &str| needle.is_empty() || s.to_lowercase().contains(&needle);
    let concepts = lib.listing.collections.iter().filter(|c| hit(&c.name) || hit(&c.path)).map(|c| (NodeId::concept(Namespace::Library, &c.path), format!("{} ({})", c.name, c.path)));
    let papers = lib.listing.papers.iter().filter(|p| hit(&p.citekey)).map(|p| (NodeId::literature(Namespace::Library, &p.citekey), p.citekey.clone()));
    concepts.chain(papers).filter(|(n, _)| n != me && !linked.contains(n)).take(limit).collect()
}

/// A node's mind-map links: each one opens its page or is removed, and a
/// search links it to another concept or paper.
fn links_section(ui: &mut egui::Ui, lib: &OpenedLibrary, me: &NodeId, filter: &mut String, pending: &mut Vec<ResearchCommand>, chosen: &mut Option<Selected>) {
    ui.label(style::prominent("Mind-map links"));
    let linked = lib.links_of(me);
    if linked.is_empty() {
        ui.label(style::supporting("Not linked to anything yet."));
    }
    for other in &linked {
        ui.horizontal_wrapped(|ui| {
            match page_of(lib, other) {
                Some((page, name)) => {
                    if ui.add(style::button(name)).on_hover_text("Open its page").clicked() {
                        *chosen = Some(page);
                    }
                }
                None => {
                    ui.label(style::metadata(other.to_string()));
                }
            }
            if ui.add(style::button("Remove")).on_hover_text("Remove this link from the mind map").clicked() {
                pending.push(ResearchCommand::Link(LinkCommand::Remove { a: me.clone(), b: other.clone() }));
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Link to").size(type_scale::BODY));
        ui.add(egui::TextEdit::singleline(filter).hint_text("concept or paper").desired_width(220.0));
    });
    if !filter.trim().is_empty() {
        let found = link_candidates(lib, me, &linked, filter, 8);
        if found.is_empty() {
            ui.label(style::supporting("Nothing else matches."));
        }
        for (node, name) in found {
            if ui.add(style::button(format!("Link {name}")).wrap()).clicked() {
                pending.push(ResearchCommand::Link(LinkCommand::Add { source: me.clone(), target: node }));
                filter.clear();
            }
        }
    }
}

/// `1 paper`, `3 papers`.
fn count(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

fn kind_word(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Topic => "Topic",
        EntityKind::Project => "Project",
        EntityKind::Paper => "Paper",
        EntityKind::Equation => "Equation",
    }
}

/// One level of a concept tree, with its sub-concepts folded under it.
fn tree_level(ui: &mut egui::Ui, lib: &OpenedLibrary, kind: EntityKind, parent: &str, selected: &Selected, chosen: &mut Option<Selected>) {
    for c in lib.listing.children(parent, kind) {
        let here = Selected::Concept { kind, path: c.path.clone() };
        let count = lib.listing.papers_in(&c.path, kind).len();
        let text = RichText::new(format!("{} ({count})", c.name)).size(type_scale::BODY);
        if lib.listing.children(&c.path, kind).is_empty() {
            if ui.selectable_label(*selected == here, text).clicked() {
                *chosen = Some(here);
            }
        } else {
            let id = ui.make_persistent_id(("kw_lib_tree", kind_word(kind), &c.path));
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
                .show_header(ui, |ui| {
                    if ui.selectable_label(*selected == here, text).clicked() {
                        *chosen = Some(here.clone());
                    }
                })
                .body(|ui| tree_level(ui, lib, kind, &c.path, selected, chosen));
        }
    }
}

fn paper_list(ui: &mut egui::Ui, papers: Vec<&Paper>, chosen: &mut Option<Selected>) {
    if papers.is_empty() {
        ui.label(style::supporting("No papers filed here."));
        return;
    }
    for p in papers {
        let r = ui.add(style::button(p.citekey.clone()).wrap());
        if r.clicked() {
            *chosen = Some(Selected::Paper(p.citekey.clone()));
        }
    }
}

fn paper_page(ui: &mut egui::Ui, lib: &OpenedLibrary, paper: &Paper, chosen: &mut Option<Selected>) {
    if ui.add(style::button("Back to all papers")).clicked() {
        *chosen = Some(Selected::All);
    }
    ui.label(style::page_heading(paper.citekey.clone()));
    let access = match paper.access {
        Access::Open => "open",
        Access::Restricted => "restricted",
    };
    let mut meta = vec![format!("access: {access}")];
    if !paper.topics.is_empty() {
        meta.push(format!("topics: {}", paper.topics.join(", ")));
    }
    if !paper.projects.is_empty() {
        meta.push(format!("projects: {}", paper.projects.join(", ")));
    }
    ui.label(style::metadata(meta.join(" · ")));
    ui.separator();
    match lib.notes(paper) {
        Some(text) => notes(ui, text),
        None => {
            ui.label(style::supporting(format!("No notes in this ZIP ({}).", paper.notes)));
        }
    }
}

/// A paper's notes, read-only: Markdown headings as headings, the rest as
/// wrapped research text. Not a full Markdown renderer.
fn notes(ui: &mut egui::Ui, text: &str) {
    for line in text.lines() {
        let trimmed = line.trim_start();
        let hashes = trimmed.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
            ui.add_space(6.0);
            let title = trimmed[hashes..].trim();
            let rich = if hashes <= 2 { style::section_heading(title) } else { style::prominent(title) };
            ui.label(rich);
        } else if trimmed.is_empty() {
            ui.add_space(4.0);
        } else {
            ui.add(egui::Label::new(RichText::new(line).size(type_scale::BODY)).wrap());
        }
    }
}

fn empty_page(ui: &mut egui::Ui, state: Option<&LoadState>) {
    ui.add_space(12.0);
    match state {
        Some(LoadState::Reading(name)) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(format!("Reading and checking {name}…")).size(type_scale::BODY));
            });
        }
        _ => {
            ui.label(style::section_heading("Read your kovan library here"));
            ui.add(egui::Label::new(style::supporting(
                "Export the library from desktop kovan (or run kovan-cli export-zip), then choose Open library ZIP. \
                 The ZIP is checked against its manifest and read in this tab; nothing is uploaded. \
                 Link concepts and papers here, then Export ZIP and import it in desktop kovan.",
            )).wrap());
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn counts_read_as_english() {
        assert_eq!(count(1, "paper"), "1 paper");
        assert_eq!(count(3, "concept"), "3 concepts");
    }

    /// Methodology: draw the page headless at desktop (1280 pt) and phone
    /// (390 pt) width, empty, then with the sample library opened, a
    /// concept chosen and a paper's notes shown; then (2026-12-18, #2133
    /// step 3) a link added, repeated and removed through the page's
    /// command queue, and the "Link to…" search. Pass: every frame draws
    /// without a panic; on a phone the concept panel starts folded; a
    /// chosen paper's page is reached; the search offers the matching
    /// concept and not one already linked; the link lands, the repeat is
    /// refused with a message, the removal clears it (2 edits).
    ///
    /// Result (2026-12-17): passes; with the step 3 checks (2026-12-18):
    /// passes.
    #[test]
    fn the_library_page_draws_empty_and_opened() {
        for width in [1280.0_f32, 390.0] {
            let ctx = egui::Context::default();
            let mut view = LibraryView::new();
            let input = || egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 800.0))),
                ..Default::default()
            };
            let frame = |view: &mut LibraryView| {
                let _ = ctx.run_ui(input(), |ui| view.show(ui));
            };
            frame(&mut view);
            assert_eq!(view.panel_open, width >= super::super::NARROW);
            view.open_bytes(&ctx, "lib.zip".into(), crate::library::tests::sample_zip());
            for _ in 0..200 {
                if matches!(view.loader.state(), Some(LoadState::Ready(_))) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            frame(&mut view);
            view.selected = Selected::Concept { kind: EntityKind::Topic, path: "htgrs/fuel".into() };
            frame(&mut view);
            view.selected = Selected::Paper("wang2018".into());
            frame(&mut view);
            assert!(matches!(view.loader.state(), Some(LoadState::Ready(_))));
            // Link the paper to a concept the way the page's button does,
            // draw the next frame (which applies it), then remove it.
            let wang = NodeId::literature(Namespace::Library, "wang2018");
            let fuel = NodeId::concept(Namespace::Library, "htgrs/fuel");
            let lib = match view.loader.state() {
                Some(LoadState::Ready(l)) => l,
                _ => panic!("open"),
            };
            let offered = link_candidates(&lib, &wang, &[], "FUEL", 8);
            assert_eq!(offered, vec![(fuel.clone(), "Fuel (htgrs/fuel)".to_string())]);
            assert!(link_candidates(&lib, &wang, &[fuel.clone()], "fuel", 8).is_empty());
            assert_eq!(page_of(&lib, &fuel).map(|p| p.1), Some("Fuel".to_string()));
            view.pending.push(ResearchCommand::Link(LinkCommand::Add { source: wang.clone(), target: fuel.clone() }));
            frame(&mut view);
            assert!(matches!(view.message, Some(Ok(_))));
            let lib = match view.loader.state() {
                Some(LoadState::Ready(l)) => l,
                _ => panic!("open"),
            };
            assert_eq!(lib.links_of(&wang), vec![fuel.clone()]);
            view.pending.push(ResearchCommand::Link(LinkCommand::Add { source: fuel.clone(), target: wang.clone() }));
            frame(&mut view);
            assert!(matches!(view.message, Some(Err(_))), "a repeated link is refused and said so");
            view.pending.push(ResearchCommand::Link(LinkCommand::Remove { a: fuel.clone(), b: wang.clone() }));
            frame(&mut view);
            let lib = match view.loader.state() {
                Some(LoadState::Ready(l)) => l,
                _ => panic!("open"),
            };
            assert!(lib.links_of(&wang).is_empty());
            assert_eq!(lib.edits, 2);
            assert!(now_secs() > 1_700_000_000);
        }
    }
}
