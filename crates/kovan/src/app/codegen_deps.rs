//! The Codegen dependency manager (gh:#2185): the crate's `[dependencies]`,
//! removal where nothing uses one, and an opt-in crates.io search.
//!
//! The researcher's goal is to get a library into the crate, or out of it,
//! without hand-editing `Cargo.toml`. They need: what the crate depends on
//! now, why one cannot be removed, and a way to find another. Next natural
//! action: add it, or go back to the function.
//!
//! **Nothing is sent until the researcher ticks the box**, and then only the
//! words searched for, or the name of the crate being added. The panel plans
//! nothing itself: it returns a [`DepsAction`] and the view applies it to
//! the shared session, so Undo covers it.

use std::sync::{Arc, RwLock};

use bugis::egui;
use bugis::style::type_scale;
use kovan_codegen::project::cargo_manifest::{Dependency, ManifestError};
use kovan_codegen::project::crates_io::{has_std_feature_in, parse_search, parse_versions, search_url, versions_url, Found};
use kovan_codegen::project::manifest_edit::{list_dependencies, removable, select_version, workspace_declares, EditError, Listed};
use kovan_codegen::project::std_gate::{has_std_feature, std_forwarded, std_only, StdUse};
use kovan_literature::zotero::search::HttpRequest;

use crate::lookup_net::HttpBackend;

/// How a page is fetched: its address in, its body out.
pub type Fetch = fn(&str) -> Result<String, String>;

/// Fetch `url` from crates.io.
fn fetch_crates_io(url: &str) -> Result<String, String> {
    // crates.io asks automated clients to say who they are.
    let agent = format!("kovan/{} (crate search; +https://github.com/theodoreOnzGit/outram-park-backend)", env!("CARGO_PKG_VERSION"));
    let request = HttpRequest { method: "GET".to_string(), url: url.to_string(), headers: Vec::new(), body: None };
    match HttpBackend::for_agent(&agent).fetch(&request) {
        Ok(r) if r.status == 200 => Ok(String::from_utf8_lossy(&r.body).into_owned()),
        Ok(r) => Err(format!("crates.io answered {}", r.status)),
        Err(e) => Err(format!("could not reach crates.io: {e}")),
    }
}

/// What the panel asks the view to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DepsAction {
    Add(Dependency, StdUse),
    Remove(String),
    /// Declare `std = []` and make the crate root `no_std` without it.
    MakeStd,
}

/// One dependency and whether it can go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub listed: Listed,
    /// Why Remove is off; `None` when it is on.
    pub kept: Option<String>,
    /// What the crate's `std` feature does with it.
    pub std: Option<&'static str>,
}

/// The rows for a manifest. Reads every source, so it runs off the UI thread.
pub fn rows(manifest: &str, sources: &[(String, String)]) -> Vec<Row> {
    let sources: Vec<(&str, &str)> = sources.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    let (only, forwarded) = (std_only(manifest), std_forwarded(manifest));
    list_dependencies(manifest)
        .into_iter()
        .map(|listed| {
            let kept = if listed.own_table {
                Some("it has its own table: edit Cargo.toml by hand".to_string())
            } else {
                match removable(manifest, &listed.name, &sources) {
                    Ok(()) => None,
                    Err(EditError::Manifest(ManifestError::StillUsed { in_file })) => Some(format!("{in_file} uses it")),
                    Err(EditError::UsedByFeature { feature }) => Some(format!("the feature `{feature}` names it")),
                    Err(e) => Some(format!("{e:?}")),
                }
            };
            let std = if only.contains(&listed.name) {
                Some("only with std")
            } else {
                forwarded.contains(&listed.name).then_some("std forwarded")
            };
            Row { listed, kept, std }
        })
        .collect()
}

/// A reply from crates.io.
enum Reply {
    Search(Result<Vec<Found>, String>),
    /// The chosen version, and whether it has a `std` feature.
    Version { name: String, features: Vec<String>, version: Result<(String, bool), String> },
}

type Slot<T> = Arc<RwLock<Option<T>>>;

/// Run `work` on a thread and hand back where its answer will appear.
fn background<T: Send + Sync + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Slot<T> {
    let slot: Slot<T> = Arc::new(RwLock::new(None));
    let out = Arc::clone(&slot);
    std::thread::spawn(move || {
        let done = work();
        match out.write() {
            Ok(mut guard) => *guard = Some(done),
            // A poisoned slot means the UI side panicked; nothing to report to.
            Err(_) => {}
        }
    });
    slot
}

fn take<T>(slot: &Option<Slot<T>>) -> Option<T> {
    slot.as_ref().and_then(|s| match s.write() {
        Ok(mut guard) => guard.take(),
        Err(_) => None,
    })
}

pub struct DepsPanel {
    /// Shown in place of the diagram.
    pub open: bool,
    /// The researcher has allowed crates.io requests (not remembered).
    pub allowed: bool,
    pub query: String,
    /// Features for the next crate added, comma separated.
    pub features: String,
    /// What `std` does with the next crate added; `None` chooses: forward
    /// its `std` feature if it has one.
    pub std_choice: Option<StdUse>,
    results: Option<Result<Vec<Found>, String>>,
    pending: Option<Slot<Reply>>,
    rows: Option<Vec<Row>>,
    reading: Option<Slot<Vec<Row>>>,
    error: Option<String>,
    fetch: Fetch,
}

impl Default for DepsPanel {
    fn default() -> Self {
        Self::with_fetch(fetch_crates_io)
    }
}

/// What the panel is shown.
pub struct DepsContext<'a> {
    /// The crate's `Cargo.toml`, as it is in the session.
    pub manifest: &'a str,
    /// The workspace root's manifest, read only.
    pub workspace: Option<&'a str>,
}

impl DepsPanel {
    /// A panel fetching through `fetch`.
    pub fn with_fetch(fetch: Fetch) -> Self {
        Self { open: false, allowed: false, query: String::new(), features: String::new(), std_choice: None, results: None, pending: None, rows: None, reading: None, error: None, fetch }
    }

    /// Whether a background job is running.
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.reading.is_some()
    }

    /// The manifest or a source changed: read the rows again.
    pub fn invalidate(&mut self) {
        self.rows = None;
        self.reading = None;
    }

    pub fn needs_rows(&self) -> bool {
        self.open && self.rows.is_none() && self.reading.is_none()
    }

    pub fn read_rows(&mut self, manifest: String, sources: Vec<(String, String)>) {
        self.reading = Some(background(move || rows(&manifest, &sources)));
    }

    #[cfg(test)]
    pub fn rows(&self) -> Option<&[Row]> {
        self.rows.as_deref()
    }

    fn feature_list(&self) -> Vec<String> {
        self.features.split(',').map(str::trim).filter(|f| !f.is_empty()).map(str::to_string).collect()
    }

    /// Search crates.io for the query, if allowed.
    pub fn search(&mut self) {
        if !self.allowed || self.query.trim().is_empty() {
            return;
        }
        let (fetch, url) = (self.fetch, search_url(&self.query));
        self.error = None;
        self.pending = Some(background(move || {
            Reply::Search(match fetch(&url) {
                Ok(json) => parse_search(&json),
                Err(e) => Err(e),
            })
        }));
    }

    /// Add `name`: as `workspace = true` at once when the workspace declares
    /// it, else after asking crates.io for its newest stable version.
    pub fn choose(&mut self, name: &str, context: &DepsContext) -> Option<DepsAction> {
        if list_dependencies(context.manifest).iter().any(|d| d.name.replace('-', "_") == name.replace('-', "_")) {
            self.error = Some(format!("`{name}` is already a dependency."));
            return None;
        }
        let features = self.feature_list();
        if context.workspace.is_some_and(|w| workspace_declares(w, name)) {
            // Whether it has a `std` feature is not known here: not guessed.
            let std_use = if has_std_feature(context.manifest) { self.std_choice.unwrap_or_default() } else { StdUse::Plain };
            return Some(DepsAction::Add(Dependency { name: name.to_string(), version: String::new(), features }, std_use));
        }
        let url = match versions_url(name) {
            Some(u) if self.allowed => u,
            _ => return None,
        };
        let (fetch, name) = (self.fetch, name.to_string());
        self.error = None;
        self.pending = Some(background(move || {
            let version = fetch(&url).and_then(|json| {
                let all = parse_versions(&json)?;
                let version = select_version(&all).ok_or_else(|| "it has no stable version".to_string())?;
                let std = has_std_feature_in(&json, &version);
                Ok((version, std))
            });
            Reply::Version { name, features, version }
        }));
        None
    }

    fn poll(&mut self, context: &DepsContext) -> Option<DepsAction> {
        if let Some(rows) = take(&self.reading) {
            self.reading = None;
            self.rows = Some(rows);
        }
        match take(&self.pending) {
            Some(Reply::Search(found)) => {
                self.pending = None;
                self.results = Some(found);
                None
            }
            Some(Reply::Version { name, features, version }) => {
                self.pending = None;
                match version {
                    Ok((version, has_std)) => {
                        let automatic = if has_std { StdUse::Forward } else { StdUse::Plain };
                        let std_use = if has_std_feature(context.manifest) { self.std_choice.unwrap_or(automatic) } else { StdUse::Plain };
                        Some(DepsAction::Add(Dependency { name, version, features }, std_use))
                    }
                    Err(e) => {
                        self.error = Some(format!("`{name}` not added: {e}"));
                        None
                    }
                }
            }
            None => None,
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, context: &DepsContext) -> Option<DepsAction> {
        let mut action = self.poll(context);
        if self.busy() {
            ui.ctx().request_repaint();
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("codegen_deps").show(ui, |ui| {
            ui.label(egui::RichText::new("Dependencies").size(type_scale::SECTION_HEADING));
            match &self.rows {
                None => {
                    ui.spinner();
                }
                Some(rows) if rows.is_empty() => {
                    ui.weak("None yet.");
                }
                Some(rows) => {
                    for row in rows {
                        ui.horizontal_wrapped(|ui| {
                            let button = egui::Button::new("Remove").min_size(egui::vec2(40.0, type_scale::BUTTON_HEIGHT));
                            let removed = ui.add_enabled(row.kept.is_none(), button);
                            if removed.clicked() {
                                action = Some(DepsAction::Remove(row.listed.name.clone()));
                            }
                            ui.label(egui::RichText::new(&row.listed.written).monospace());
                            if let Some(std) = row.std {
                                ui.colored_label(ui.visuals().warn_fg_color, std);
                            }
                            if let Some(why) = &row.kept {
                                ui.weak(format!("kept: {why}"));
                            }
                        });
                    }
                }
            }
            ui.add_space(16.0);
            if has_std_feature(context.manifest) {
                ui.horizontal_wrapped(|ui| {
                    ui.label("The next crate added:");
                    let label = |c: Option<StdUse>| match c {
                        None => "forward its std feature if it has one",
                        Some(StdUse::Plain) => "plain, nothing about std",
                        Some(StdUse::Forward) => "forward its std feature",
                        Some(StdUse::Only) => "only with std",
                    };
                    egui::ComboBox::from_id_salt("codegen_std").width(280.0).selected_text(label(self.std_choice)).show_ui(ui, |ui| {
                        for choice in [None, Some(StdUse::Plain), Some(StdUse::Forward), Some(StdUse::Only)] {
                            ui.selectable_value(&mut self.std_choice, choice, label(choice));
                        }
                    });
                });
            } else {
                ui.label("This crate has no `std` feature.");
                let make = egui::Button::new("Make std opt-in").min_size(egui::vec2(40.0, type_scale::BUTTON_HEIGHT));
                if ui.add(make).on_hover_text("Adds std = [] and makes src/lib.rs no_std without it. Check shows what then needs std; Undo takes it back.").clicked() {
                    action = Some(DepsAction::MakeStd);
                }
            }
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Add from crates.io").size(type_scale::PROMINENT));
            ui.checkbox(&mut self.allowed, "Allow crates.io requests (sends the words you search for)");
            ui.horizontal_wrapped(|ui| {
                let field = ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Search crates.io…").desired_width(260.0));
                let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let ready = self.allowed && !self.query.trim().is_empty() && self.pending.is_none();
                let search = egui::Button::new("Search").min_size(egui::vec2(40.0, type_scale::BUTTON_HEIGHT));
                if ui.add_enabled(ready, search).on_disabled_hover_text("Tick the box and type something").clicked() || (entered && ready) {
                    self.search();
                }
                ui.add(egui::TextEdit::singleline(&mut self.features).hint_text("features, comma separated").desired_width(200.0));
                if self.pending.is_some() {
                    ui.spinner();
                }
            });
            if let Some(e) = &self.error {
                ui.colored_label(ui.visuals().warn_fg_color, e);
            }
            let mut wanted = None;
            match &self.results {
                Some(Err(e)) => {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                Some(Ok(found)) if found.is_empty() => {
                    ui.weak("No crate matches.");
                }
                Some(Ok(found)) => {
                    for hit in found {
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            let declared = context.workspace.is_some_and(|w| workspace_declares(w, &hit.name));
                            let add = egui::Button::new("Add").min_size(egui::vec2(40.0, type_scale::BUTTON_HEIGHT));
                            if ui.add_enabled(self.pending.is_none(), add).clicked() {
                                wanted = Some(hit.name.clone());
                            }
                            ui.label(egui::RichText::new(&hit.name).strong());
                            if declared {
                                ui.weak("the workspace's version");
                            } else {
                                ui.weak(hit.newest.as_deref().unwrap_or("no stable version"));
                            }
                        });
                        ui.label(&hit.description);
                    }
                }
                None => {}
            }
            if let Some(name) = wanted {
                action = self.choose(&name, context).or(action.take());
            }
        });
        action
    }
}
