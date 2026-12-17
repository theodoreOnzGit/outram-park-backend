// SPDX-License-Identifier: AGPL-3.0-only
//! The research library page (#2133, step 2): open a library ZIP exported
//! by desktop kovan and read its concepts, papers and notes, read-only.
//!
//! The researcher's goal: read their library where desktop kovan is not
//! installed (a phone, a borrowed machine). What they need: the concept
//! tree, which papers each concept holds, and a paper's notes. Next
//! action: choose a concept, then a paper. Nothing is uploaded: the ZIP is
//! read in the tab.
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
use kovan_core::library::Paper;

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
    #[cfg(target_arch = "wasm32")]
    slot: bugis::web_demo::files::FileSlot,
    /// The browser's chooser is open: poll for its file (it arrives
    /// asynchronously, with no input event to draw a frame).
    #[cfg(target_arch = "wasm32")]
    picking: bool,
    #[cfg(not(target_arch = "wasm32"))]
    dialog: egui_file_dialog::FileDialog,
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
            #[cfg(target_arch = "wasm32")]
            slot: bugis::web_demo::files::FileSlot::default(),
            #[cfg(target_arch = "wasm32")]
            picking: false,
            #[cfg(not(target_arch = "wasm32"))]
            dialog: egui_file_dialog::FileDialog::new(),
        }
    }

    /// Open `bytes` as a library ZIP named `name` (the picker's result; a
    /// host or test can hand one in directly).
    pub fn open_bytes(&mut self, ctx: &egui::Context, name: String, bytes: Vec<u8>) {
        let ctx = ctx.clone();
        self.selected = Selected::All;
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

    /// Draw the page.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.poll_picker(&ctx);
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
            if !narrow {
                if let Some(lib) = lib {
                    ui.label(style::metadata(format!(
                        "{} · {} · {} · exported {} · read-only",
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
            }
            Selected::Paper(key) => match lib.paper(&key) {
                Some(paper) => paper_page(ui, lib, paper, &mut chosen),
                None => {
                    ui.label(style::supporting(format!("No paper {key} in this library.")));
                }
            },
        }
        if let Some(c) = chosen {
            self.selected = c;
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
                 This page is read-only for now.",
            )).wrap());
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// Methodology: draw the page headless at desktop (1280 pt) and phone
    /// (390 pt) width, empty, then with the sample library opened, a
    /// concept chosen and a paper's notes shown. Pass: every frame draws
    /// without a panic; on a phone the concept panel starts folded; a
    /// chosen paper's page is reached.
    ///
    /// Result (2026-12-17): passes.
    #[test]
    fn counts_read_as_english() {
        assert_eq!(count(1, "paper"), "1 paper");
        assert_eq!(count(3, "concept"), "3 concepts");
    }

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
        }
    }
}
