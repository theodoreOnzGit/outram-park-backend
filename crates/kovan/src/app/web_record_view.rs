// SPDX-License-Identifier: AGPL-3.0-only
//! The **website record** window: a saved website's address, when it was
//! read, **Open Website** (the system's default browser), a link check, and
//! the PDFs and further addresses attached to it.
//!
//! The data and every check are [`kovan_notes::web_record`]. Reading,
//! attaching and the link check run on their own threads. Nothing here
//! keeps a copy of the page or says it is unchanged.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use kovan_notes::web_citation::is_web_url;
use kovan_notes::web_record::{self, Attachments, WebRecord};

use crate::entity::Access;
use crate::root::KovanRoot;

/// What the window asks of the app.
pub enum WebRecordAction {
    /// Choose a PDF to attach (answered by [`WebRecordView::attach`]).
    PickPdf,
    /// Open this attached PDF in the reader.
    OpenPdf(PathBuf),
}

/// A record as loaded: with its attachments and where each PDF is now, or
/// why the attachments could not be read.
struct Loaded {
    record: WebRecord,
    attached: Result<(Attachments, Vec<Option<PathBuf>>), String>,
}

/// Finished work from a thread: a fresh load (`None`: not a website record,
/// or unreadable), with a message to show.
type Reload = (Option<Loaded>, String);

fn load(root: &KovanRoot, citekey: &str) -> Reload {
    let record = match web_record::list(root) {
        Ok(all) => all.into_iter().find(|r| r.citekey == citekey),
        Err(e) => return (None, e.to_string()),
    };
    let Some(record) = record else {
        return (None, String::new());
    };
    let attached = match web_record::attachments(root, citekey) {
        Ok(a) => {
            let found = a.pdf.iter().map(|p| web_record::locate(root, citekey, p)).collect();
            Ok((a, found))
        }
        Err(e) => Err(e.to_string()),
    };
    (Some(Loaded { record, attached }), String::new())
}

/// What a link check found, in words. The record is never changed by it.
fn link_report(url: &str, fetch: super::web_cite::Fetch) -> String {
    match fetch(url) {
        Ok(_) => "The address answered. The page may still have changed since you read it.".to_string(),
        Err(e) => format!("Warning: the address did not give a page ({e}). The citation record is kept."),
    }
}

/// The window's state.
pub struct WebRecordView {
    shown: Option<Loaded>,
    loading: Option<Receiver<Reload>>,
    checking: Option<Receiver<String>>,
    message: String,
    new_url: String,
    new_label: String,
    fetch: super::web_cite::Fetch,
}

impl Default for WebRecordView {
    fn default() -> Self {
        WebRecordView {
            shown: None,
            loading: None,
            checking: None,
            message: String::new(),
            new_url: String::new(),
            new_label: String::new(),
            fetch: super::web_cite::fetch_page,
        }
    }
}

impl WebRecordView {
    /// Show `citekey`'s record, if it is a website record; else nothing.
    pub fn show_if_website(&mut self, root: &KovanRoot, citekey: &str) {
        let (shown, message) = load(root, citekey);
        self.shown = shown;
        self.message = message;
        self.loading = None;
        self.checking = None;
        self.new_url.clear();
        self.new_label.clear();
    }

    /// Run `change` on the shown record off the UI thread, then reload.
    fn change(&mut self, root: KovanRoot, change: impl FnOnce(&KovanRoot, &str) -> Result<(), web_record::AttachError> + Send + 'static) {
        let Some(shown) = &self.shown else {
            return;
        };
        if self.loading.is_some() {
            return;
        }
        let citekey = shown.record.citekey.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let outcome = change(&root, &citekey);
            let (loaded, message) = load(&root, &citekey);
            let message = match outcome {
                Ok(()) => message,
                Err(e) => format!("Not added: {e}"),
            };
            // A closed receiver means the window moved on.
            let _ = tx.send((loaded, message));
        });
        self.loading = Some(rx);
    }

    /// Attach the PDF the researcher picked to the shown record.
    pub fn attach(&mut self, root: KovanRoot, pdf: PathBuf) {
        self.change(root, move |root, key| web_record::attach_pdf(root, key, &pdf, None));
    }

    fn poll(&mut self) {
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok((loaded, message)) => {
                    self.loading = None;
                    if loaded.is_some() {
                        self.shown = loaded;
                    }
                    self.message = message;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.loading = None;
                    self.message = "saving stopped unexpectedly".to_string();
                }
            }
        }
        if let Some(rx) = &self.checking {
            match rx.try_recv() {
                Ok(report) => {
                    self.checking = None;
                    self.message = report;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.checking = None;
                    self.message = "the link check stopped unexpectedly".to_string();
                }
            }
        }
    }

    /// Draw the window, if a record is shown.
    pub fn ui(&mut self, ctx: &egui::Context, root: &KovanRoot) -> Option<WebRecordAction> {
        self.shown.as_ref()?;
        self.poll();
        if self.loading.is_some() || self.checking.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let screen = ctx.content_rect();
        let width = (screen.width() - 32.0).clamp(240.0, 520.0);
        let mut open = true;
        let mut action = None;
        egui::Window::new("Website record")
            .open(&mut open)
            .collapsible(true)
            .resizable(false)
            // Without this the window stops at egui's default height and the
            // last rows are scrolled out of sight.
            .default_height(screen.height() - 160.0)
            .default_pos(screen.center() - egui::vec2(width / 2.0, 220.0))
            .show(ctx, |ui| {
                ui.set_width(width);
                bugis::style::reading_style(ui);
                bugis::style::outline_fields(ui);
                egui::ScrollArea::vertical()
                    .max_height((screen.height() - 160.0).max(120.0))
                    .show(ui, |ui| action = self.body(ui, root));
            });
        if !open {
            self.shown = None;
        }
        action
    }

    fn body(&mut self, ui: &mut egui::Ui, root: &KovanRoot) -> Option<WebRecordAction> {
        let shown = self.shown.as_ref()?;
        let r = &shown.record;
        let mut action = None;
        ui.strong(&r.title);
        if !r.author.is_empty() {
            ui.label(&r.author);
        }
        ui.label(&r.url);
        ui.label(format!(
            "Read {}  \u{b7}  Published {}  \u{b7}  {}",
            r.accessed,
            if r.published.is_empty() { "not stated" } else { &r.published },
            if r.access == Access::Open { "Open" } else { "Proprietary" },
        ));
        ui.weak("The live page may differ from what you read then.");
        let url = r.url.clone();
        let mut check = false;
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(is_web_url(&url), bugis::style::primary_button(ui, "Open Website")).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&url));
            }
            check = ui.add_enabled(self.checking.is_none(), bugis::style::button("Check link")).clicked();
            if self.checking.is_some() || self.loading.is_some() {
                ui.spinner();
            }
        });
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        let mut add = false;
        match &shown.attached {
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            Ok((all, found)) => {
                ui.separator();
                ui.strong("PDFs (optional)");
                for (pdf, at) in all.pdf.iter().zip(found) {
                    let name = pdf.path.rsplit(['/', '\\']).next().unwrap_or(&pdf.path);
                    ui.horizontal_wrapped(|ui| match at {
                        Some(path) => {
                            if ui.add(bugis::style::button(name)).on_hover_text(&pdf.path).clicked() {
                                action = Some(WebRecordAction::OpenPdf(path.clone()));
                            }
                        }
                        None => {
                            ui.label(format!("{name}: not found at {}", pdf.path));
                        }
                    });
                }
                if ui.add(bugis::style::button("Attach PDF\u{2026}")).on_hover_text("The file stays where it is").clicked() {
                    action = Some(WebRecordAction::PickPdf);
                }
                ui.separator();
                ui.strong("Other addresses");
                for u in &all.url {
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(is_web_url(&u.url), bugis::style::button("Open")).clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(&u.url));
                        }
                        ui.label(if u.label.is_empty() { u.url.clone() } else { format!("{}: {}", u.label, u.url) });
                    });
                }
                ui.add(egui::TextEdit::singleline(&mut self.new_url).hint_text("https://\u{2026}").desired_width(f32::INFINITY));
                ui.add(egui::TextEdit::singleline(&mut self.new_label).hint_text("what it is, e.g. archive").desired_width(f32::INFINITY));
                add = ui.add_enabled(is_web_url(&self.new_url), bugis::style::button("Add address")).clicked();
            }
        }
        if check {
            let (tx, rx) = channel();
            let (fetch, ctx) = (self.fetch, ui.ctx().clone());
            std::thread::spawn(move || {
                // A closed receiver means the window moved on.
                let _ = tx.send(link_report(&url, fetch));
                ctx.request_repaint();
            });
            self.checking = Some(rx);
        }
        if add {
            let (url, label) = (std::mem::take(&mut self.new_url), std::mem::take(&mut self.new_label));
            self.change(root.clone(), move |root, key| web_record::add_url(root, key, &url, &label));
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kovan_notes::web_citation::{self, PageMetadata, WebCitation};

    fn dead(_: &str) -> Result<super::super::web_cite::Fetched, String> {
        Err("the site answered 404".to_string())
    }

    /// A saved website is listed under Websites and, chosen there, opens its
    /// record over its notes; a dead link warns and keeps the record; a PDF
    /// attaches and is offered. `KOVAN_SHOT_DIR` / `KOVAN_SHOT_WIDTH` take a
    /// picture.
    #[test]
    fn a_saved_website_reopens_with_its_record_and_attachments() {
        use crate::app::literature_list::{LiteratureAction, LiteratureList};
        let dir = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(dir.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let mut c = WebCitation::from_page("https://ocw.mit.edu/c", "https://ocw.mit.edu/c", "2026-12-28T08:00:00Z", &PageMetadata::default());
        c.title = "Reactor Physics".into();
        c.citekey = "mitreactor".into();
        let key = web_citation::save(&root, &c).expect("saved");

        let corpus = crate::standard_corpus::StandardCorpus::for_root(Some(&root));
        let list = LiteratureList::build(Some(&root), &corpus);
        let group = list.groups.iter().find(|g| g.title == "Websites").expect("Websites group");
        let chosen = group.items[0].action();
        assert!(matches!(chosen, Some(LiteratureAction::Website(k)) if k == key));

        let mut app = crate::app::DigitiseApp::default();
        app.home.open_dir(root.path());
        app.literature_action(LiteratureAction::Website(key.clone()));
        assert_eq!(app.view, crate::app::View::KvimEditor, "its notes open");
        let view = &mut app.web_record;
        assert_eq!(view.shown.as_ref().map(|s| s.record.url.as_str()), Some("https://ocw.mit.edu/c"));

        assert!(link_report("https://ocw.mit.edu/c", dead).contains("record is kept"));

        let pdf = root.path().join("notes.pdf");
        std::fs::write(&pdf, b"%PDF-1").expect("write");
        view.attach(root.clone(), pdf);
        for _ in 0..400 {
            view.poll();
            if view.loading.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        match view.shown.as_ref().map(|s| &s.attached) {
            Some(Ok((all, found))) => {
                assert_eq!(all.pdf.len(), 1, "{}", view.message);
                assert!(found[0].is_some());
            }
            Some(Err(e)) => panic!("{e}"),
            None => panic!("no record shown"),
        }

        let ctx = egui::Context::default();
        bugis::style::install_fonts(&ctx);
        bugis::Theme::GruvboxDark.apply(&ctx);
        let width = std::env::var("KOVAN_SHOT_WIDTH").ok().and_then(|w| w.parse().ok()).unwrap_or(1200.0);
        let size = egui::vec2(width, 800.0);
        let mut shots = crate::app::headless_shot::Shooter::default();
        for _ in 0..20 {
            shots.frame_with_events(&ctx, size, Vec::new(), |ui| {
                view.ui(ui.ctx(), &root);
            });
        }
        let out = shots.frame_with_events(&ctx, size, Vec::new(), |ui| {
            view.ui(ui.ctx(), &root);
        });
        if let Some(d) = std::env::var_os("KOVAN_SHOT_DIR") {
            shots.save(&ctx, out, size, ctx.global_style().visuals.panel_fill, &PathBuf::from(d).join(format!("web-record-{width}.png")));
        }
        assert!(view.shown.is_some());
    }
}
