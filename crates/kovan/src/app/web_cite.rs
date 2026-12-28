//! The **Ingest Website** window (GitHub #2159; ~~Save Web Citation~~,
//! renamed 2026-12-28) and **Open in External
//! Browser** (#2160): cite a web page from its pasted address.
//!
//! Every field can be typed by hand, so saving never depends on the page
//! being fetched or drawn. **Read page details** fetches it and fills only
//! the fields still empty. Nothing is written until **Save**. The fetch and
//! the save run on their own threads.

use std::sync::mpsc::{channel, Receiver, TryRecvError};

use kovan_literature::zotero::search::HttpRequest;
use kovan_notes::web_citation::{self, is_web_url, PageMetadata, SourceType, WebCitation};

use crate::entity::Access;
use crate::lookup_net::HttpBackend;
use crate::root::KovanRoot;

/// What fetching a page gives: the address it ended at and what it says
/// about itself.
pub type Fetched = (String, PageMetadata);

/// How a page is fetched (a test hands in its own).
pub type Fetch = fn(&str) -> Result<Fetched, String>;

/// Fetch `url` and read its metadata.
pub(super) fn fetch_page(url: &str) -> Result<Fetched, String> {
    if !is_web_url(url) {
        return Err("only http and https addresses, without a user name or password".to_string());
    }
    let request = HttpRequest { method: "GET".to_string(), url: url.to_string(), headers: Vec::new(), body: None };
    let agent = crate::lookup_net::user_agent(None);
    // Public addresses only: the URL, and every redirect, is untrusted.
    let response = match HttpBackend::public_web(&agent).fetch(&request) {
        Ok(r) => r,
        Err(e) => return Err(format!("could not read the page: {e}")),
    };
    if response.status != 200 {
        return Err(format!("the site answered {}", response.status));
    }
    if response.body.starts_with(b"%PDF") {
        return Err("this address is a PDF: download it and use Ingest PDF".to_string());
    }
    let html_type = response.content_type.as_deref().is_none_or(|t| {
        let t = t.to_ascii_lowercase();
        t.contains("html") || t.starts_with("text/")
    });
    if !html_type {
        return Err("this address is not a web page; enter the details by hand".to_string());
    }
    let html = String::from_utf8_lossy(&response.body);
    let meta = web_citation::page_metadata(&html, &response.url);
    Ok((response.url, meta))
}

/// The window's state.
pub struct WebCiteForm {
    open: bool,
    citation: WebCitation,
    /// The researcher typed a citekey: stop suggesting one.
    key_typed: bool,
    fetch: Fetch,
    fetching: Option<Receiver<Result<Fetched, String>>>,
    /// A saved citekey, and why it was not filed where asked, if not.
    saving: Option<Receiver<Result<(String, Option<String>), String>>>,
    /// The BibTeX being pasted, to fill the fields from.
    bibtex: String,
    /// Enter was pressed in the address field last frame.
    entered: bool,
    /// The concept to file the saved page under, and whether it is a
    /// project: set when opened from a Mindmap node.
    file_under: Option<(String, bool)>,
    /// The last save worked but filing under that concept did not.
    filing_error: Option<String>,
    /// What went wrong, or what was filled in.
    message: String,
    /// Where each button was drawn, for the test's clicks.
    #[cfg(test)]
    buttons: std::collections::BTreeMap<&'static str, egui::Rect>,
}

impl Default for WebCiteForm {
    fn default() -> Self {
        WebCiteForm {
            open: false,
            citation: WebCitation::default(),
            key_typed: false,
            fetch: fetch_page,
            fetching: None,
            saving: None,
            bibtex: String::new(),
            entered: false,
            file_under: None,
            filing_error: None,
            message: String::new(),
            #[cfg(test)]
            buttons: Default::default(),
        }
    }
}

/// Put `from` into `into` when `into` is still empty.
fn fill(into: &mut String, from: &str) {
    if into.trim().is_empty() {
        *into = from.to_string();
    }
}

impl WebCiteForm {
    /// Whether the window is showing (the top bar highlights its tab).
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Show an empty form, read now. A form already open is left as it is.
    pub fn show(&mut self) {
        if self.open {
            return;
        }
        self.open = true;
        self.file_under = None;
        self.bibtex.clear();
        self.key_typed = false;
        self.message.clear();
        self.citation = WebCitation {
            accessed: kovan_notes::util::utc_now_iso8601(),
            access: Access::Restricted,
            ..WebCitation::default()
        };
    }

    /// [`Self::show`] from a Mindmap node: what is saved is filed under
    /// `concept`. A form already open keeps what is typed in it.
    pub fn show_under(&mut self, concept: String, project: bool) {
        self.show();
        self.file_under = Some((concept, project));
    }

    /// Why the last saved page was not filed under its concept, once.
    pub fn take_filing_error(&mut self) -> Option<String> {
        self.filing_error.take()
    }

    /// The citation as it would be saved: an empty final address is the
    /// pasted one.
    fn as_saved(&self) -> WebCitation {
        let mut c = self.citation.clone();
        if c.final_url.trim().is_empty() {
            c.final_url = c.original_url.clone();
        }
        c
    }

    /// Take in what the workers have finished. The citekey saved, once.
    fn poll(&mut self) -> Option<String> {
        if let Some(rx) = &self.fetching {
            match rx.try_recv() {
                Ok(Ok((final_url, meta))) => {
                    self.fetching = None;
                    let from = WebCitation::from_page(&self.citation.original_url, &final_url, &self.citation.accessed, &meta);
                    let c = &mut self.citation;
                    fill(&mut c.final_url, &from.final_url);
                    fill(&mut c.title, &from.title);
                    fill(&mut c.author, &from.author);
                    fill(&mut c.publisher, &from.publisher);
                    fill(&mut c.published, &from.published);
                    fill(&mut c.doi, &from.doi);
                    fill(&mut c.modified, &from.modified);
                    fill(&mut c.isbn, &from.isbn);
                    c.also_stated = from.also_stated;
                    if c.kind == SourceType::default() {
                        c.kind = from.kind;
                    }
                    self.message = "Filled the empty fields from the page. Check them before saving.".to_string();
                }
                Ok(Err(e)) => {
                    self.fetching = None;
                    self.message = e;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.fetching = None;
                    self.message = "reading the page stopped unexpectedly".to_string();
                }
            }
        }
        let done = match &self.saving {
            Some(rx) => rx.try_recv(),
            None => return None,
        };
        match done {
            Ok(Ok((key, unfiled))) => {
                self.filing_error = unfiled;
                self.saving = None;
                self.open = false;
                Some(key)
            }
            Ok(Err(e)) => {
                self.saving = None;
                self.message = e;
                None
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.saving = None;
                self.message = "saving stopped unexpectedly".to_string();
                None
            }
        }
    }

    fn start_fetch(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let (fetch, url, ctx) = (self.fetch, self.citation.original_url.trim().to_string(), ctx.clone());
        std::thread::spawn(move || {
            // A closed receiver means the window went away: nothing to tell.
            let _ = tx.send(fetch(&url));
            ctx.request_repaint();
        });
        self.fetching = Some(rx);
        self.message.clear();
    }

    fn start_save(&mut self, ctx: &egui::Context, root: KovanRoot) {
        let (tx, rx) = channel();
        let (citation, ctx) = (self.as_saved(), ctx.clone());
        let under = self.file_under.clone();
        std::thread::spawn(move || {
            let saved = match web_citation::save(&root, &citation) {
                Ok(key) => {
                    let unfiled = under.and_then(|(concept, project)| crate::mindmap::file_under(&root, &key, &concept, project).err());
                    Ok((key, unfiled))
                }
                Err(e) => Err(format!("Not saved: {e}")),
            };
            let _ = tx.send(saved);
            ctx.request_repaint();
        });
        self.saving = Some(rx);
        self.message.clear();
    }

    /// Draw the window, if open. The citekey of a citation just saved.
    pub fn ui(&mut self, ctx: &egui::Context, root: Option<&KovanRoot>) -> Option<String> {
        if !self.open {
            return None;
        }
        let saved = self.poll();
        if !self.open {
            return saved;
        }
        let screen = ctx.content_rect();
        let width = (screen.width() - 32.0).clamp(240.0, 680.0);
        let mut open = true;
        let mut cancel = false;
        egui::Window::new("Ingest Website/BibTeX")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(width);
                bugis::style::reading_style(ui);
                bugis::style::outline_fields(ui);
                if let Some((concept, _)) = &self.file_under {
                    ui.label(format!("Will be filed under {concept}"));
                }
                // The fields scroll; the message and buttons stay in view.
                egui::ScrollArea::vertical().max_height((screen.height() - 240.0).max(120.0)).show(ui, |ui| self.fields(ui));
                ui.add_space(8.0);
                {
                    if !self.message.is_empty() {
                        ui.label(&self.message);
                    }
                    let busy = self.fetching.is_some() || self.saving.is_some();
                    let web = is_web_url(self.citation.original_url.trim());
                    // Enter in the address field reads the page.
                    let entered = std::mem::take(&mut self.entered);
                    if entered && web && !busy {
                        self.start_fetch(ui.ctx());
                    }
                    ui.horizontal_wrapped(|ui| {
                        let read = ui.add_enabled(web && !busy, bugis::style::button("Read page details"));
                        let browse = ui.add_enabled(web, bugis::style::button("Open in External Browser"));
                        let ready = !busy && root.is_some() && !self.citation.title.trim().is_empty() && !self.citation.citekey.trim().is_empty();
                        let save = ui.add_enabled(ready, bugis::style::primary_button(ui, "Save"));
                        let close = ui.add(bugis::style::button("Cancel"));
                        #[cfg(test)]
                        for (name, r) in [("read", &read), ("browse", &browse), ("save", &save), ("cancel", &close)] {
                            self.buttons.insert(name, r.rect);
                        }
                        if read.clicked() {
                            self.start_fetch(ui.ctx());
                        }
                        if browse.clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(self.citation.original_url.trim()));
                        }
                        if save.clicked() {
                            if let Some(root) = root {
                                self.start_save(ui.ctx(), root.clone());
                            }
                        }
                        cancel = close.clicked();
                        if busy {
                            ui.spinner();
                        }
                    });
                    if root.is_none() {
                        ui.label("Open a Kovan folder to save.");
                    }
                }
            });
        self.open = open && !cancel;
        saved
    }

    /// Fill the fields from the pasted BibTeX.
    fn import_bibtex(&mut self) {
        match self.citation.fill_from_bibtex(&self.bibtex) {
            Ok(message) => {
                // Its citekey stands: do not suggest over it.
                self.key_typed = !self.citation.citekey.is_empty();
                self.message = message;
            }
            Err(e) => self.message = e,
        }
    }

    fn fields(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Paste BibTeX (optional)").show(ui, |ui| {
            ui.add(egui::TextEdit::multiline(&mut self.bibtex).hint_text("@article{\u{2026}}").desired_rows(4).desired_width(f32::INFINITY));
            let ready = !self.bibtex.trim().is_empty();
            if ui.add_enabled(ready, bugis::style::button("Fill from BibTeX")).clicked() {
                self.import_bibtex();
            }
        });
        let c = &mut self.citation;
        let name = ui.label("Address (paste the page's URL, then press Enter)");
        let address = ui.add(egui::TextEdit::singleline(&mut c.original_url).desired_width(f32::INFINITY)).labelled_by(name.id);
        self.entered = address.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        text(ui, "Title (required)", &mut c.title);
        text(ui, "Author or organisation (several: join with \"and\"; {braces} keep one name whole)", &mut c.author);
        text(ui, "Publisher or website", &mut c.publisher);
        text(ui, "Published (as the page gives it)", &mut c.published);
        text(ui, "Last modified (as the page gives it)", &mut c.modified);
        text(ui, "DOI", &mut c.doi);
        text(ui, "ISBN", &mut c.isbn);
        text(ui, "Address after redirects (empty: the same)", &mut c.final_url);
        text(ui, "Accessed (UTC)", &mut c.accessed);
        if !c.also_stated.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, "The page's sources disagree. Check these; they are kept in the notes:");
            for other in &c.also_stated {
                ui.label(other);
            }
        }
        ui.label("Kind");
        egui::ComboBox::from_id_salt("web_cite_kind").selected_text(c.kind.label()).show_ui(ui, |ui| {
            for kind in SourceType::ALL {
                ui.selectable_value(&mut c.kind, kind, kind.label());
            }
        });
        ui.label("Access");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut c.access, Access::Restricted, "Proprietary");
            ui.selectable_value(&mut c.access, Access::Open, "Open");
        });
        ui.label("Notes");
        ui.add(egui::TextEdit::multiline(&mut c.notes).desired_rows(2).desired_width(f32::INFINITY));
        if !self.key_typed {
            c.citekey = match c.title.trim().is_empty() {
                true => String::new(),
                false => c.suggested_citekey(),
            };
        }
        self.key_typed |= text(ui, "Citekey (required)", &mut c.citekey);
    }
}

/// A labelled one-line field; whether it was typed in this frame.
fn text(ui: &mut egui::Ui, label: &str, value: &mut String) -> bool {
    let name = ui.label(label);
    ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY)).labelled_by(name.id).changed()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(_: &str) -> Result<Fetched, String> {
        let html = "<title>Pebble beds</title><meta name=\"author\" content=\"Ada Lovelace\"><meta property=\"og:site_name\" content=\"IAEA\">";
        let url = "https://example.org/pebbles";
        Ok((url.to_string(), web_citation::page_metadata(html, url)))
    }

    /// By real clicks: Read page details fills the empty fields and keeps a
    /// typed one, Open in External Browser asks for the address, Save writes
    /// the citation and only then. `KOVAN_SHOT_DIR` / `KOVAN_SHOT_WIDTH`
    /// take a picture.
    #[test]
    fn a_pasted_address_is_read_and_saved_by_clicks() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(dir.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let ctx = egui::Context::default();
        bugis::style::install_fonts(&ctx);
        bugis::Theme::GruvboxDark.apply(&ctx);
        let width = std::env::var("KOVAN_SHOT_WIDTH").ok().and_then(|w| w.parse().ok()).unwrap_or(1200.0);
        let size = egui::vec2(width, 900.0);
        let mut shots = crate::app::headless_shot::Shooter::default();
        let mut form = WebCiteForm { fetch: page, ..WebCiteForm::default() };
        form.show();
        form.citation.original_url = "https://example.org/pebbles".to_string();
        form.citation.publisher = "Typed by hand".to_string();
        let mut frame = |form: &mut WebCiteForm, events: Vec<egui::Event>| {
            let mut saved = None;
            let out = shots.frame_with_events(&ctx, size, events, |ui| saved = form.ui(ui.ctx(), Some(&root)));
            (out, saved)
        };
        let click = |at: egui::Pos2, pressed| {
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() },
            ]
        };
        // The window settles its height over the first frames.
        for _ in 0..20 {
            frame(&mut form, Vec::new());
        }
        let at = form.buttons["read"].center();
        frame(&mut form, click(at, true));
        frame(&mut form, click(at, false));
        for _ in 0..200 {
            if form.fetching.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            frame(&mut form, Vec::new());
        }
        assert_eq!(form.citation.title, "Pebble beds");
        assert_eq!(form.citation.publisher, "Typed by hand", "a typed field is kept");
        // The window settles its height over the first frames.
        for _ in 0..20 {
            frame(&mut form, Vec::new());
        }
        assert!(!root.bibliography_path().is_file(), "nothing written before Save");

        let at = form.buttons["browse"].center();
        frame(&mut form, click(at, true));
        let (out, _) = frame(&mut form, click(at, false));
        let opened = out.platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::OpenUrl(u) if u.url == "https://example.org/pebbles"));
        assert!(opened);

        let (out, _) = frame(&mut form, Vec::new());
        if let Some(d) = std::env::var_os("KOVAN_SHOT_DIR") {
            shots.save(&ctx, out, size, ctx.global_style().visuals.panel_fill, &std::path::PathBuf::from(d).join("web-cite.png"));
        }
        let mut frame = |form: &mut WebCiteForm, events: Vec<egui::Event>| {
            let mut saved = None;
            shots.frame_with_events(&ctx, size, events, |ui| saved = form.ui(ui.ctx(), Some(&root)));
            saved
        };
        let at = form.buttons["save"].center();
        frame(&mut form, click(at, true));
        let mut saved = frame(&mut form, click(at, false));
        for _ in 0..400 {
            if saved.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            saved = frame(&mut form, Vec::new());
        }
        let key = saved.unwrap_or_else(|| panic!("not saved: {}", form.message));
        let bib = std::fs::read_to_string(root.bibliography_path()).expect("bib");
        assert!(bib.contains(&key) && bib.contains("Pebble beds"), "{bib}");
    }

    /// Opened from a Mindmap node, the saved page is filed under it; opened
    /// from the tab afterwards, under nothing.
    #[test]
    fn a_page_added_on_a_node_is_filed_under_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(dir.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let ctx = egui::Context::default();
        let mut form = WebCiteForm::default();
        form.show_under("htgrs".to_string(), false);
        form.citation.original_url = "https://example.org/pebbles".to_string();
        form.citation.title = "Pebble beds".to_string();
        form.citation.citekey = "pebbles".to_string();
        form.start_save(&ctx, root.clone());
        let mut saved = None;
        for _ in 0..400 {
            saved = form.poll();
            if saved.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let key = saved.unwrap_or_else(|| panic!("not saved: {}", form.message));
        assert_eq!(form.take_filing_error(), None);
        use crate::entity::EntityFiles as _;
        let config = match crate::entity::EntityConfig::load(&root.paper_dir(&key)) {
            Ok(c) => c,
            Err(e) => panic!("the saved paper must load: {e}"),
        };
        assert_eq!(config.classification.topics, ["htgrs"]);
        form.show();
        assert!(form.file_under.is_none());
    }

    /// The BibTeX box fills the fields and keeps the entry's citekey.
    #[test]
    fn pasted_bibtex_fills_the_form() {
        let mut form = WebCiteForm::default();
        form.show();
        form.bibtex = "@online{iaea2020, title = {Small reactors}, url = {https://www.iaea.org/smr}}".to_string();
        form.import_bibtex();
        assert_eq!(form.citation.title, "Small reactors", "{}", form.message);
        assert_eq!((form.citation.citekey.as_str(), form.key_typed), ("iaea2020", true));
    }
}
