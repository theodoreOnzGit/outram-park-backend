//! The Codegen tab (gh:#2179 slice 2): pick a crate, pick one of its
//! functions, and see it as a canvas beside its source in Kvim. Both editors
//! share one session (#2184), so Save writes what either changed and the
//! tab bar refuses to leave while anything is unsaved.
//!
//! The researcher's goal is to read and later edit a function as typed
//! blocks without losing the Rust. They need: which crate is open, its
//! functions, the selected one drawn, and its source. Next natural action:
//! pick a function, or save. The crate folder is chosen with the file
//! picker (HARD RULE); loading and saving run on a background thread
//! (UI-thread rule), with progress shown.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use bugis::egui;
use bugis::style::type_scale;
use kovan_codegen::project::canvas_flow::{crate_functions, flow, Flow, Node, NodeKind};
use kovan_codegen::project::discovery::discover_symbols;
use kovan_codegen::project::indices::SymbolKind;
use kovan_codegen::project::session::CodegenSession;

use super::codegen_buffer::CodegenBuffer;
use super::codegen_canvas::{canvas_ui, Camera, MIN_ZOOM};
use super::kvim_editor::KvimEditorState;

/// One free function the crate defines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FnEntry {
    pub file: String,
    pub module: String,
    pub name: String,
}

/// A crate read from disk.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub root: PathBuf,
    pub files: Vec<(String, String)>,
    pub functions: Vec<FnEntry>,
    /// Files that did not parse: shown, never guessed at.
    pub unparsed: Vec<String>,
}

/// The module path a crate-relative source file defines.
pub fn module_of(file: &str) -> Option<String> {
    let rest = file.strip_prefix("src/")?.strip_suffix(".rs")?;
    let rest = rest.strip_suffix("/mod").unwrap_or(rest);
    if rest == "lib" || rest == "main" {
        return Some("crate".to_string());
    }
    Some(format!("crate::{}", rest.replace('/', "::")))
}

fn collect(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) -> Result<(), String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            match collect(&path, root, out) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            let rel = match path.strip_prefix(root) {
                Ok(r) => r.to_string_lossy().replace('\\', "/"),
                Err(_) => continue,
            };
            match std::fs::read_to_string(&path) {
                Ok(text) => out.push((rel, text)),
                Err(e) => return Err(format!("{}: {e}", path.display())),
            }
        }
    }
    Ok(())
}

/// Read a crate's `src/` and list its free functions. Runs off the UI thread.
pub fn load_crate(root: &Path) -> Result<Loaded, String> {
    let mut files = Vec::new();
    match collect(&root.join("src"), root, &mut files) {
        Ok(()) => {}
        Err(e) => return Err(e),
    }
    if files.is_empty() {
        return Err(format!("no Rust files under {}", root.join("src").display()));
    }
    let mut functions = Vec::new();
    let mut unparsed = Vec::new();
    for (file, text) in &files {
        let module = match module_of(file) {
            Some(m) => m,
            None => continue,
        };
        match discover_symbols(&module, text) {
            Ok(found) => {
                for s in found.symbols {
                    if s.kind == SymbolKind::FreeFunction && s.module == module {
                        functions.push(FnEntry { file: file.clone(), module: s.module, name: s.name });
                    }
                }
            }
            Err(_) => unparsed.push(file.clone()),
        }
    }
    Ok(Loaded { root: root.to_path_buf(), files, functions, unparsed })
}

/// What the tab asks of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodegenRequest {
    ChooseCrate,
}

/// Work running on a background thread.
type Pending = Arc<RwLock<Option<Result<Loaded, String>>>>;
type Saving = Arc<RwLock<Option<(CodegenBuffer, Result<usize, String>)>>>;

#[derive(Default)]
pub struct CodegenView {
    loading: Option<Pending>,
    saving: Option<Saving>,
    loaded: Option<Loaded>,
    error: Option<String>,
    selected: Option<FnEntry>,
    buffer: Option<CodegenBuffer>,
    editor: KvimEditorState,
    /// Set when the app refused a tab switch; shown as a banner.
    pub leave_refused: bool,
    status: Option<String>,
    camera: Camera,
    /// The selected node of the diagram.
    node: Option<usize>,
    search: String,
}

impl CodegenView {
    /// Start reading the crate at `root` in the background.
    pub fn open_crate(&mut self, root: PathBuf) {
        if self.has_unsaved() {
            self.leave_refused = true;
            return;
        }
        let pending: Pending = Arc::new(RwLock::new(None));
        let slot = Arc::clone(&pending);
        std::thread::spawn(move || {
            let result = load_crate(&root);
            match slot.write() {
                Ok(mut guard) => *guard = Some(result),
                // A poisoned slot means the UI side panicked; nothing to report to.
                Err(_) => {}
            }
        });
        self.loading = Some(pending);
        self.error = None;
    }

    /// Whether the open session holds unsaved changes (the tab-bar gate).
    pub fn has_unsaved(&self) -> bool {
        match &self.buffer {
            Some(b) => b.may_switch_tab().is_err(),
            None => false,
        }
    }

    fn poll(&mut self) {
        let done = match &self.loading {
            Some(p) => match p.write() {
                Ok(mut guard) => guard.take(),
                Err(_) => Some(Err("the loader stopped".to_string())),
            },
            None => None,
        };
        if let Some(result) = done {
            self.loading = None;
            match result {
                Ok(loaded) => {
                    self.buffer = None;
                    self.selected = None;
                    self.node = None;
                    self.editor.set_hover_band(None);
                    self.loaded = Some(loaded);
                }
                Err(e) => self.error = Some(e),
            }
        }
        let saved = match &self.saving {
            Some(s) => match s.write() {
                Ok(mut guard) => guard.take(),
                Err(_) => None,
            },
            None => None,
        };
        if let Some((buffer, result)) = saved {
            self.saving = None;
            self.buffer = Some(buffer);
            self.status = Some(match result {
                Ok(n) => format!("Saved {n} file(s). No commit was made."),
                Err(e) => format!("Not saved: {e}"),
            });
        }
    }

    fn select(&mut self, entry: FnEntry) {
        self.commit_typing();
        let loaded = match &self.loaded {
            Some(l) => l,
            None => return,
        };
        // One session per crate: keep it when moving between functions.
        let session = match self.buffer.take() {
            Some(b) => b.session().clone(),
            None => CodegenSession::open(&loaded.files),
        };
        self.buffer = Some(CodegenBuffer::open(session, &entry.file, &mut self.editor));
        self.selected = Some(entry);
        self.node = None;
        self.camera = Camera::default();
        self.editor.set_hover_band(None);
    }

    /// Record anything typed in Kvim but not yet in the session.
    fn commit_typing(&mut self) {
        if let Some(b) = self.buffer.as_mut() {
            b.commit(&self.editor);
        }
    }

    fn save(&mut self) {
        self.commit_typing();
        let (buffer, root) = match (self.buffer.take(), &self.loaded) {
            (Some(b), Some(l)) => (b, l.root.clone()),
            (b, _) => {
                self.buffer = b;
                return;
            }
        };
        let slot: Saving = Arc::new(RwLock::new(None));
        let out = Arc::clone(&slot);
        std::thread::spawn(move || {
            let mut buffer = buffer;
            let result = match buffer.session_mut().save(&root) {
                Ok(n) => Ok(n),
                Err(e) => Err(format!("{e:?}")),
            };
            match out.write() {
                Ok(mut guard) => *guard = Some((buffer, result)),
                Err(_) => {}
            }
        });
        self.saving = Some(slot);
    }

    fn discard(&mut self) {
        self.commit_typing();
        if let Some(b) = self.buffer.as_mut() {
            match b.session_mut().discard() {
                Ok(()) => self.status = Some("Unsaved changes discarded (Undo brings them back).".to_string()),
                Err(e) => self.status = Some(format!("Not discarded: {e:?}")),
            }
        }
    }

    /// The diagram of the selected function, from the session's current
    /// text, so unsaved edits show.
    fn diagram(&self) -> Option<Result<Flow, String>> {
        let (f, b, l) = match (&self.selected, &self.buffer, &self.loaded) {
            (Some(f), Some(b), Some(l)) => (f, b, l),
            _ => return None,
        };
        let files: Vec<(String, String)> = l.files.iter().map(|(p, t)| (p.clone(), b.session().text(p).unwrap_or(t).to_string())).collect();
        let text = b.session().text(&f.file).unwrap_or("");
        Some(match flow(text, &f.name, &crate_functions(&files)) {
            Ok(flow) => Ok(flow),
            Err(e) => Err(format!("Cannot draw `{}` right now: {e:?}. Keep editing the source.", f.name)),
        })
    }

    /// Select a diagram node: outline it, highlight its source and put the
    /// caret on its first line.
    fn select_node(&mut self, i: usize, node: &Node) {
        self.node = Some(i);
        if node.lines.is_empty() {
            self.editor.set_hover_band(None);
        } else {
            self.editor.jump_to_line(node.lines.start + 1);
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, diagram: &Option<Result<Flow, String>>) -> Option<CodegenRequest> {
        let mut request = None;
        ui.horizontal_wrapped(|ui| {
            if ui.add(button("Open crate…")).on_hover_text("Choose a crate folder (one with src/)").clicked() {
                request = Some(CodegenRequest::ChooseCrate);
            }
            let idle = self.saving.is_none();
            let (undo, redo) = match &self.buffer {
                Some(b) => (idle && b.session().can_undo(), idle && b.session().can_redo()),
                None => (false, false),
            };
            if ui.add_enabled(undo, button("Undo")).clicked() {
                if let Some(b) = self.buffer.as_mut() {
                    b.undo(&mut self.editor);
                }
            }
            if ui.add_enabled(redo, button("Redo")).clicked() {
                if let Some(b) = self.buffer.as_mut() {
                    b.redo(&mut self.editor);
                }
            }
            let unsaved = self.has_unsaved();
            if ui.add_enabled(unsaved && idle, button("Save")).on_hover_text("Write the changed files. No git commit.").clicked() {
                self.save();
            }
            if ui.add_enabled(unsaved && idle, button("Discard")).on_hover_text("Go back to the saved text; Undo brings it back").clicked() {
                self.discard();
            }
            ui.separator();
            let drawable = matches!(diagram, Some(Ok(_)));
            if ui.add_enabled(drawable, button("−")).on_hover_text("Zoom out").clicked() {
                self.camera.zoom_about(egui::vec2(300.0, 300.0), 1.0 / 1.2);
            }
            if ui.add_enabled(drawable, button("+")).on_hover_text("Zoom in").clicked() {
                self.camera.zoom_about(egui::vec2(300.0, 300.0), 1.2);
            }
            if ui.add_enabled(drawable, button("Fit")).on_hover_text("Show the whole function").clicked() {
                self.camera.fit = Some(MIN_ZOOM);
            }
            ui.separator();
            match &self.loaded {
                Some(l) => {
                    let name = l.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let title = match &self.selected {
                        Some(f) => format!("{name} › {}", f.name),
                        None => name,
                    };
                    ui.label(egui::RichText::new(title).size(type_scale::NAVIGATION)).on_hover_text(l.root.display().to_string());
                }
                None => {
                    ui.weak("No crate open");
                }
            }
            if let Some(Ok(d)) = diagram {
                ui.label(egui::RichText::new(&d.signature).monospace().size(type_scale::METADATA).weak());
            }
            if self.loading.is_some() {
                ui.spinner();
                ui.weak("Reading the crate…");
            }
            if self.saving.is_some() {
                ui.spinner();
                ui.weak("Saving…");
            }
        });
        request
    }

    fn function_list(&mut self, ui: &mut egui::Ui, loaded: &Loaded) {
        ui.set_min_width(ui.available_width());
        ui.label(egui::RichText::new("Functions").size(type_scale::PROMINENT));
        ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search functions…").desired_width(f32::INFINITY));
        if !loaded.unparsed.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, format!("{} file(s) did not parse", loaded.unparsed.len()))
                .on_hover_text(loaded.unparsed.join("\n"));
        }
        let wanted = self.search.to_lowercase();
        let mut pick = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                for f in loaded.functions.iter().filter(|f| f.name.to_lowercase().contains(&wanted)) {
                    let on = self.selected.as_ref() == Some(f);
                    if ui.selectable_label(on, &f.name).on_hover_text(format!("{} ({})", f.module, f.file)).clicked() {
                        pick = Some(f.clone());
                    }
                }
            });
        });
        if let Some(f) = pick {
            self.select(f);
        }
    }

    fn inspector(&mut self, ui: &mut egui::Ui, diagram: &Option<Result<Flow, String>>) {
        ui.set_min_width(ui.available_width());
        let flow = match diagram {
            Some(Ok(f)) => Some(f),
            _ => None,
        };
        if let Some((flow, i)) = flow.zip(self.node).filter(|(f, i)| *i < f.nodes.len()) {
            let node = &flow.nodes[i];
            ui.label(egui::RichText::new("Selected block").size(type_scale::PROMINENT));
            ui.label(egui::RichText::new(&node.title).monospace());
            let kind = match node.kind {
                NodeKind::Param => "parameter",
                NodeKind::Block | NodeKind::Result => node.subtitle.as_str(),
            };
            ui.weak(kind);
            for e in flow.edges.iter().filter(|e| e.to == i && !e.control) {
                let port = node.inputs.get(e.port).map(String::as_str).unwrap_or("");
                ui.label(format!("{port}  ←  {}", flow.nodes[e.from].title));
            }
            ui.separator();
        }
        ui.label(egui::RichText::new("Source (Kvim)").size(type_scale::PROMINENT));
        let editing = self.saving.is_none();
        match self.buffer.as_mut() {
            Some(b) if editing => {
                let _ = b.ui(ui, &mut self.editor, None);
            }
            Some(_) | None => {
                ui.weak(if editing { "Pick a function" } else { "Saving…" });
            }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<CodegenRequest> {
        self.poll();
        if self.loading.is_some() || self.saving.is_some() {
            ui.ctx().request_repaint();
        }
        let diagram = self.diagram();
        let request = self.toolbar(ui, &diagram);
        if self.leave_refused {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ui.visuals().warn_fg_color, "Unsaved changes: Save or Discard before leaving Codegen.");
                if ui.button("OK").clicked() {
                    self.leave_refused = false;
                }
            });
        }
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        if let Some(s) = &self.status {
            ui.weak(s);
        }
        let loaded = match &self.loaded {
            Some(l) => l.clone(),
            None => {
                ui.add_space(24.0);
                ui.label(egui::RichText::new("Open a crate to see its functions as blocks beside their source.").size(type_scale::BODY));
                return request;
            }
        };
        let width = ui.available_width();
        egui::Panel::left("codegen_functions").resizable(true).default_size((width * 0.16).max(140.0)).max_size((width * 0.22).max(150.0)).show(ui, |ui| {
            self.function_list(ui, &loaded);
        });
        // Highlight the selected block's lines, following edits to the source.
        let band = match (&diagram, self.node) {
            (Some(Ok(f)), Some(i)) => f.nodes.get(i).map(|n| n.lines.clone()).filter(|l| !l.is_empty()),
            _ => None,
        };
        self.editor.set_hover_band(band);
        egui::Panel::right("codegen_source").resizable(true).default_size((width * 0.3).max(220.0)).max_size((width * 0.42).max(240.0)).show(ui, |ui| {
            self.inspector(ui, &diagram);
        });
        let mut drawn = None;
        egui::CentralPanel::default().show(ui, |ui| match &diagram {
            Some(Ok(f)) => drawn = Some(canvas_ui(ui, f, &mut self.camera, self.node)),
            // Editing never blocks on analysis: the source stays editable.
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().warn_fg_color, e);
            }
            None => {
                ui.weak("Pick a function on the left.");
            }
        });
        if let (Some(d), Some(Ok(f))) = (drawn, &diagram) {
            if let Some(node) = d.clicked.and_then(|i| f.nodes.get(i).map(|n| (i, n))) {
                self.select_node(node.0, node.1);
                ui.ctx().request_repaint();
            }
            // Double-clicking a call to one of the crate's functions opens it.
            let callee = d.opened.and_then(|i| f.nodes.get(i)).filter(|n| n.subtitle == "ƒ this crate");
            if let Some(entry) = callee.and_then(|n| loaded.functions.iter().find(|e| e.name == n.title)) {
                self.select(entry.clone());
            }
        }
        request
    }
}

/// A toolbar button at BUGIS's size.
fn button(text: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(text).size(type_scale::BODY)).min_size(egui::vec2(40.0, type_scale::BUTTON_HEIGHT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_paths_follow_the_file_layout() {
        assert_eq!(module_of("src/lib.rs").as_deref(), Some("crate"));
        assert_eq!(module_of("src/kinetics.rs").as_deref(), Some("crate::kinetics"));
        assert_eq!(module_of("src/mesh/mod.rs").as_deref(), Some("crate::mesh"));
        assert_eq!(module_of("src/mesh/cells.rs").as_deref(), Some("crate::mesh::cells"));
        assert_eq!(module_of("build.rs"), None);
    }

    fn fixture(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kovan-codegen-view-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (p, t) in [("src/lib.rs", "pub mod kinetics;\npub fn top() {}\n"), ("src/kinetics.rs", "pub(crate) fn decay(x: f64) -> f64 { x * 2.0 }\n"), ("src/broken.rs", "fn b( {\n")] {
            let path = dir.join(p);
            match std::fs::create_dir_all(path.parent().unwrap_or(&dir)).and_then(|_| std::fs::write(&path, t)) {
                Ok(()) => {}
                Err(e) => panic!("fixture: {e}"),
            }
        }
        dir
    }

    #[test]
    fn a_crate_loads_its_functions_and_reports_unparsable_files() {
        let dir = fixture("load");
        let loaded = match load_crate(&dir) {
            Ok(l) => l,
            Err(e) => panic!("load failed: {e}"),
        };
        let names: Vec<&str> = loaded.functions.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["decay", "top"]);
        assert_eq!(loaded.unparsed, ["src/broken.rs"]);
        assert!(load_crate(&dir.join("nope")).is_err());
    }

    fn frame(ctx: &egui::Context, view: &mut CodegenView, n: usize, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            time: Some(n as f64 * 0.1),
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))),
            events,
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = view.ui(ui);
            });
        });
    }

    #[test]
    fn selecting_a_block_moves_the_caret_and_the_diagram_follows_edits() {
        let dir = fixture("select");
        let ctx = egui::Context::default();
        let mut view = CodegenView::default();
        view.loaded = match load_crate(&dir) {
            Ok(l) => Some(l),
            Err(e) => panic!("{e}"),
        };
        let decay = match view.loaded.as_ref().and_then(|l| l.functions.iter().find(|f| f.name == "decay").cloned()) {
            Some(f) => f,
            None => panic!("no decay"),
        };
        view.select(decay);
        frame(&ctx, &mut view, 0, Vec::new());
        let block = match view.diagram() {
            Some(Ok(f)) => f.nodes.iter().position(|n| n.kind == NodeKind::Block).map(|i| (i, f.nodes[i].clone())),
            _ => None,
        };
        let (i, node) = match block {
            Some(b) => b,
            None => panic!("no block"),
        };
        view.select_node(i, &node);
        frame(&ctx, &mut view, 1, Vec::new());
        assert_eq!(view.node, Some(i));
        assert_eq!(node.lines, 0..1);
        // An unsaved edit shows in the diagram, and Undo takes it back.
        let session = view.buffer.as_mut().map(|b| b.session_mut());
        match session.map(|s| s.edit_text("src/kinetics.rs", "pub(crate) fn decay(x: f64) -> f64 { let y = x; y * 3.0 }\n")) {
            Some(Ok(())) => {}
            other => panic!("edit failed: {other:?}"),
        }
        let blocks = |v: &CodegenView| match v.diagram() {
            Some(Ok(f)) => f.nodes.iter().filter(|n| n.kind == NodeKind::Block).count(),
            _ => 0,
        };
        assert_eq!(blocks(&view), 2);
        frame(&ctx, &mut view, 2, Vec::new());
        if let Some(b) = view.buffer.as_mut() {
            b.undo(&mut view.editor);
        }
        assert_eq!(blocks(&view), 1);
    }

    /// Open (background), pick a function, edit it, see the leave gate, save
    /// (background) and see the gate lift, all headless.
    #[test]
    fn open_pick_edit_save_round_trip_headless() {
        let dir = fixture("roundtrip");
        let ctx = egui::Context::default();
        let mut view = CodegenView::default();
        view.open_crate(dir.clone());
        let mut n = 0;
        while view.loaded.is_none() && n < 200 {
            frame(&ctx, &mut view, n, Vec::new());
            std::thread::sleep(std::time::Duration::from_millis(5));
            n += 1;
        }
        let decay = match view.loaded.as_ref().and_then(|l| l.functions.iter().find(|f| f.name == "decay").cloned()) {
            Some(f) => f,
            None => panic!("crate did not load"),
        };
        view.select(decay);
        frame(&ctx, &mut view, n, Vec::new());
        assert!(!view.has_unsaved());
        match view.buffer.as_mut().map(|b| b.session_mut().edit_text("src/kinetics.rs", "pub(crate) fn decay(x: f64) -> f64 { x * 3.0 }\n")) {
            Some(Ok(())) => {}
            other => panic!("edit failed: {other:?}"),
        }
        assert!(view.has_unsaved(), "the leave gate is up");
        view.save();
        while view.saving.is_some() && n < 400 {
            n += 1;
            frame(&ctx, &mut view, n, Vec::new());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!view.has_unsaved(), "saved");
        match std::fs::read_to_string(dir.join("src/kinetics.rs")) {
            Ok(t) => assert_eq!(t, "pub(crate) fn decay(x: f64) -> f64 { x * 3.0 }\n"),
            Err(e) => panic!("{e}"),
        }
    }
}
