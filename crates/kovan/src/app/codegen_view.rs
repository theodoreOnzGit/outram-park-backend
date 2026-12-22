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

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use bugis::egui;
use bugis::style::type_scale;
use kovan_codegen::project::block_ops::{self, BlockError};
use kovan_codegen::project::canvas_edit::{add_arms, insert_at, set_operand, with_gate, EditError, Template};
use kovan_codegen::project::canvas_flow::{file_items, flow, merge_items, Anchor, FileItems, Flow, Node, NodeKind};
use kovan_codegen::project::diagnostics::VerificationState;
use kovan_codegen::project::methods::{methods_of, value_type, Method};
use kovan_codegen::project::new_item::{create, members, NewItem, NewItemError};
use kovan_codegen::project::prelude_view::{self, Choice, ViewError};
use kovan_codegen::project::reaching::function_tests;
use kovan_codegen::project::manifest_edit::{remove_dependency, set_dependency_std, workspace_declares};
use kovan_codegen::project::std_gate::{gate_function, has_std_feature, make_std_opt_in, Needs};
use kovan_core::source_transaction::FileEdit;
use kovan_codegen::project::discovery::discover_symbols;
use kovan_codegen::project::indices::SymbolKind;
use kovan_codegen::project::session::CodegenSession;
use kovan_codegen::project::test_run::{function_states, run_checked, watch_args, RunReport, Watch};
use kovan_core::source_transaction::Transaction;

use super::codegen_buffer::CodegenBuffer;
use super::codegen_canvas::{canvas_ui, to_diagram, Camera, CanvasDrawn, Extras, MenuItem, MIN_ZOOM};
use super::codegen_compiler::compiler_only_functions;
use super::codegen_deps::{DepsAction, DepsContext, DepsPanel};
use super::codegen_new::NewPanel;
use super::codegen_prelude::PreludePanel;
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
    /// The structs and enums, listed like the functions.
    pub types: Vec<FnEntry>,
    /// Files that did not parse: shown, never guessed at.
    pub unparsed: Vec<String>,
    /// Each file's functions and enums, in the order of `files`; read with
    /// the crate so drawing never parses the whole of it.
    pub items: Vec<FileItems>,
    /// `Cargo.toml`, edited through the same session.
    pub manifest: Option<String>,
    /// The workspace root's `Cargo.toml`, if the crate is in one: read only.
    pub workspace: Option<String>,
    /// Tests, examples, benches and the build script: read only, so a
    /// dependency they use is not removed.
    pub others: Vec<(String, String)>,
}

impl Loaded {
    /// The files the shared session holds: the sources and the manifest.
    fn session_files(&self) -> Vec<(String, String)> {
        let mut files = self.files.clone();
        files.extend(self.manifest.iter().map(|m| (MANIFEST.to_string(), m.clone())));
        files
    }
}

const MANIFEST: &str = "Cargo.toml";

/// The manifest of the workspace holding `root`: the nearest one at or above
/// it with a `[workspace]` table.
fn workspace_manifest(root: &Path) -> Option<String> {
    root.ancestors().find_map(|dir| {
        let text = std::fs::read_to_string(dir.join(MANIFEST)).ok()?;
        text.lines().any(|l| l.trim().starts_with("[workspace")).then_some(text)
    })
}

/// The selected function's diagram, rebuilt only when a file's text changes.
struct Cache {
    name: String,
    file: String,
    flow: Result<Arc<Flow>, String>,
    /// Per node, the variable it defines and that value's methods.
    methods: Arc<Vec<Option<(String, Vec<Method>)>>>,
}

/// The free functions, structs and enums of `files`, and the files that did
/// not parse.
fn list_items(files: &[(String, String)]) -> (Vec<FnEntry>, Vec<FnEntry>, Vec<String>) {
    let (mut functions, mut types, mut unparsed) = (Vec::new(), Vec::new(), Vec::new());
    for (file, text) in files {
        let module = match module_of(file) {
            Some(m) => m,
            None => continue,
        };
        match discover_symbols(&module, text) {
            Ok(found) => {
                for s in found.symbols {
                    let entry = FnEntry { file: file.clone(), module: s.module.clone(), name: s.name };
                    match s.kind {
                        SymbolKind::FreeFunction if s.module == module => functions.push(entry),
                        SymbolKind::Struct | SymbolKind::Enum => types.push(entry),
                        _ => {}
                    }
                }
            }
            Err(_) => unparsed.push(file.clone()),
        }
    }
    (functions, types, unparsed)
}

/// The word shown beside each function after a run, by `module::name`.
/// These are software-test results, not scientific V&V.
fn marks_of(files: &[(String, String)], report: &RunReport, ran_tests: bool) -> HashMap<String, &'static str> {
    let modules: Vec<(&str, String, &str)> = files.iter().filter_map(|(p, t)| Some((p.as_str(), module_of(p)?, t.as_str()))).collect();
    let listed: Vec<(&str, &str, &str)> = modules.iter().map(|(p, m, t)| (*p, m.as_str(), *t)).collect();
    let tests = function_tests(&listed);
    let states = function_states(&report.errors, &report.outcomes, &tests);
    tests
        .iter()
        .zip(states)
        .filter_map(|(f, (id, state))| {
            let word = match state {
                VerificationState::CompileError => "error",
                VerificationState::TestFailure => "fails",
                VerificationState::VerifiedByTest => "passes",
                VerificationState::Incomplete if !ran_tests => return None,
                VerificationState::Incomplete if f.tests.is_empty() => "no test",
                VerificationState::Incomplete => "not run",
            };
            Some((id, word))
        })
        .collect()
}

fn mark_colour(word: &str, ink: &bugis::Ink) -> egui::Color32 {
    match word {
        "passes" => ink.ok,
        "fails" | "error" => ink.error,
        _ => ink.muted,
    }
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
    let (functions, types, unparsed) = list_items(&files);
    let items = files.iter().map(|(_, text)| file_items(text)).collect();
    let manifest = std::fs::read_to_string(root.join(MANIFEST)).ok();
    let mut others = Vec::new();
    for dir in ["tests", "examples", "benches"] {
        if root.join(dir).is_dir() {
            match collect(&root.join(dir), root, &mut others) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
    }
    if let Ok(build) = std::fs::read_to_string(root.join("build.rs")) {
        others.push(("build.rs".to_string(), build));
    }
    Ok(Loaded { root: root.to_path_buf(), files, functions, types, unparsed, items, manifest, workspace: workspace_manifest(root), others })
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
    cache: Option<Cache>,
    /// A block being dragged from the left panel.
    dragging: Option<Dragged>,
    /// A `cargo` run in the background.
    checking: Option<Checking>,
    /// What the last run said; dropped as soon as a file changes.
    report: Option<(Result<RunReport, String>, bool)>,
    /// The last run's word for each function.
    marks: HashMap<String, &'static str>,
    /// What a save re-runs. Per session: saving the choice would change the
    /// settings schema.
    watch: Watch,
    /// The "New…" form and the prelude view.
    new: NewPanel,
    prelude: PreludePanel,
    /// The struct or enum shown in place of a diagram.
    shown_type: Option<FnEntry>,
    /// The selected block's statement being edited: node, as it was, as typed.
    statement: Option<(usize, String, String)>,
    /// Put the keyboard in the statement box on the next frame.
    focus_statement: bool,
    /// Blocks moved by hand, by function and block; the picture only.
    offsets: HashMap<(String, String), egui::Vec2>,
    /// The block being dragged and how far it has come.
    drag: Option<(usize, egui::Vec2)>,
    /// The compiler's answer, running or done.
    asking: Option<Arc<RwLock<Option<Result<Vec<String>, String>>>>>,
    compiler: Option<Result<Vec<String>, String>>,
    /// The dependency manager.
    deps: DepsPanel,
}

/// A finished run: cargo's answer, whether tests ran, and the marks.
type Ran = (Result<RunReport, String>, bool, HashMap<String, &'static str>);

/// The slot a run fills, and whether it runs tests.
type Checking = (Arc<RwLock<Option<Ran>>>, bool);

/// What the left panel offers to drop on the canvas.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Dragged {
    Block(Template),
    Function(FnEntry),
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
                    self.cache = None;
                    self.report = None;
                    self.checking = None;
                    self.marks.clear();
                    self.shown_type = None;
                    self.statement = None;
                    self.offsets.clear();
                    self.compiler = None;
                    self.asking = None;
                    self.new.clear();
                    self.prelude = PreludePanel::default();
                    self.deps.invalidate();
                    self.editor.set_hover_band(None);
                    self.loaded = Some(loaded);
                }
                Err(e) => self.error = Some(e),
            }
        }
        let ran = match &self.checking {
            Some((slot, tests)) => match slot.write() {
                Ok(mut guard) => guard.take(),
                Err(_) => Some((Err("the run stopped".to_string()), *tests, HashMap::new())),
            },
            None => None,
        };
        if let Some((report, tests, marks)) = ran {
            self.checking = None;
            self.report = Some((report, tests));
            self.marks = marks;
        }
        let answered = match &self.asking {
            Some(slot) => match slot.write() {
                Ok(mut guard) => guard.take(),
                Err(_) => Some(Err("the run stopped".to_string())),
            },
            None => None,
        };
        if let Some(found) = answered {
            self.asking = None;
            self.compiler = Some(found);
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
            if result.is_ok() && self.watch != Watch::Off {
                let watch = self.watch.clone();
                self.run(Some(watch));
            }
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
            None => CodegenSession::open(&loaded.session_files()),
        };
        self.buffer = Some(CodegenBuffer::open(session, &entry.file, &mut self.editor));
        self.selected = Some(entry);
        self.node = None;
        self.shown_type = None;
        self.statement = None;
        self.drag = None;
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

    /// Run `cargo check` on the saved files, then the tests `tests` picks
    /// for the selected function (`None` only checks).
    fn run(&mut self, tests: Option<Watch>) {
        let root = match &self.loaded {
            Some(l) => l.root.clone(),
            None => return,
        };
        let selected = self.selected.as_ref().map(|f| (f.module.clone(), format!("{}::{}", f.module, f.name)));
        let slot = Arc::new(RwLock::new(None));
        let out = Arc::clone(&slot);
        let testing = tests.is_some();
        std::thread::spawn(move || {
            let files = load_crate(&root).map(|l| l.files).unwrap_or_default();
            let (module, id) = selected.unwrap_or_else(|| ("crate".to_string(), String::new()));
            let args = tests.and_then(|watch| {
                let modules: Vec<(&str, String, &str)> = files.iter().filter_map(|(p, t)| Some((p.as_str(), module_of(p)?, t.as_str()))).collect();
                let listed: Vec<(&str, &str, &str)> = modules.iter().map(|(p, m, t)| (*p, m.as_str(), *t)).collect();
                let reaching = function_tests(&listed).into_iter().find(|f| f.id == id).map(|f| f.tests).unwrap_or_default();
                watch_args(&watch, &module, &reaching)
            });
            let ran = args.is_some();
            let result = run_checked(&root, args);
            let marks = result.as_ref().map(|r| marks_of(&files, r, ran)).unwrap_or_default();
            match out.write() {
                Ok(mut guard) => *guard = Some((result, ran, marks)),
                Err(_) => {}
            }
        });
        self.report = None;
        self.marks.clear();
        self.checking = Some((slot, testing));
    }

    /// Ask the compiler for the functions the parser cannot see.
    fn ask_compiler(&mut self) {
        let l = match &self.loaded {
            Some(l) => l,
            None => return,
        };
        let root = l.root.clone();
        let files: Vec<(String, String)> = l.files.iter().filter_map(|(p, t)| Some((module_of(p)?, t.clone()))).collect();
        let slot = Arc::new(RwLock::new(None));
        let out = Arc::clone(&slot);
        std::thread::spawn(move || {
            let found = compiler_only_functions(&root, &files);
            match out.write() {
                Ok(mut guard) => *guard = Some(found),
                Err(_) => {}
            }
        });
        self.compiler = None;
        self.asking = Some(slot);
    }

    /// Whether the last run found an error in `file`.
    fn file_fails(&self, file: &str) -> bool {
        match &self.report {
            Some((Ok(r), _)) => r.errors.iter().any(|e| in_file(&e.file, file)),
            _ => false,
        }
    }

    /// The nodes drawn from a line the last run found an error on.
    fn failing_nodes(&self, flow: &Flow) -> Vec<usize> {
        let (file, errors) = match (&self.selected, &self.report) {
            (Some(f), Some((Ok(r), _))) => (&f.file, &r.errors),
            _ => return Vec::new(),
        };
        flow.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| errors.iter().any(|e| in_file(&e.file, file) && e.line >= 1 && n.lines.contains(&(e.line - 1))))
            .map(|(i, _)| i)
            .collect()
    }

    fn check_results(&self, ui: &mut egui::Ui) {
        if let Some((_, tests)) = &self.checking {
            ui.spinner();
            ui.weak(if *tests { "Running the tests…" } else { "Checking…" });
            return;
        }
        let (result, tests) = match &self.report {
            Some(r) => r,
            None => return,
        };
        ui.label(egui::RichText::new("Checks").size(type_scale::PROMINENT));
        let ink = bugis::Ink::of_ui(ui);
        match result {
            Err(e) => {
                ui.colored_label(ink.error, e);
            }
            Ok(r) if !r.errors.is_empty() => {
                egui::ScrollArea::vertical().id_salt("codegen_errors").max_height(120.0).show(ui, |ui| {
                    for e in &r.errors {
                        ui.colored_label(ink.error, format!("{}:{}  {}", e.file, e.line, e.message));
                    }
                });
            }
            Ok(r) => {
                ui.colored_label(ink.ok, "Compiles.");
                if *tests {
                    let passed = r.outcomes.iter().filter(|t| t.passed == Some(true)).count();
                    let failed: Vec<&str> = r.outcomes.iter().filter(|t| t.passed == Some(false)).map(|t| t.name.as_str()).collect();
                    if r.outcomes.is_empty() {
                        ui.colored_label(ink.warn, "This crate has no library tests.");
                    } else {
                        ui.label(format!("{passed} test(s) passed, {} failed", failed.len()));
                    }
                    for name in failed {
                        ui.colored_label(ink.error, name);
                    }
                }
            }
        }
        ui.separator();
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

    /// Bring the session's texts into `loaded`, parsing only what changed,
    /// and say whether anything did.
    fn refresh_texts(&mut self) -> bool {
        let (b, l) = match (&self.buffer, &mut self.loaded) {
            (Some(b), Some(l)) => (b, l),
            _ => return false,
        };
        let mut changed = false;
        // Files an edit created or removed (the prelude), then Undo restores.
        let now = b.session().files();
        let gone: Vec<usize> = (0..l.files.len()).filter(|i| !now.iter().any(|(p, _)| *p == l.files[*i].0)).collect();
        for i in gone.into_iter().rev() {
            l.files.remove(i);
            l.items.remove(i);
            changed = true;
        }
        for (path, text) in now {
            if path.starts_with("src/") && !l.files.iter().any(|(p, _)| *p == path) {
                l.items.push(file_items(&text));
                l.files.push((path, text));
                changed = true;
            }
        }
        for ((path, text), items) in l.files.iter_mut().zip(l.items.iter_mut()) {
            if let Some(now) = b.session().text(path) {
                if now != text {
                    *text = now.to_string();
                    *items = file_items(now);
                    changed = true;
                }
            }
        }
        if let (Some(manifest), Some(now)) = (&mut l.manifest, b.session().text(MANIFEST)) {
            if now != manifest {
                *manifest = now.to_string();
                changed = true;
            }
        }
        if changed {
            let (functions, types, unparsed) = list_items(&l.files);
            l.functions = functions;
            l.types = types;
            l.unparsed = unparsed;
            // Results describe the text they ran on.
            self.report = None;
            self.marks.clear();
            self.compiler = None;
            self.cache = None;
            self.prelude.invalidate();
            self.deps.invalidate();
        }
        changed
    }

    /// The diagram of the selected function, from the session's current
    /// text, so unsaved edits show.
    fn diagram(&mut self) -> Option<Result<Arc<Flow>, String>> {
        self.refresh_texts();
        let (f, l) = match (&self.selected, &self.loaded) {
            (Some(f), Some(l)) => (f, l),
            _ => return None,
        };
        let cached = self.cache.as_ref().filter(|c| c.name == f.name && c.file == f.file);
        if let Some(c) = cached {
            return Some(c.flow.clone());
        }
        let text = l.files.iter().find(|(p, _)| *p == f.file).map(|(_, t)| t.as_str()).unwrap_or("");
        let mut context = merge_items(l.items.iter());
        context.std.crates = Needs::of(l.manifest.as_deref().unwrap_or(""), Vec::new()).crates;
        let drawn = match flow(text, &f.name, &context) {
            Ok(flow) => Ok(Arc::new(flow)),
            Err(e) => Err(format!("Cannot draw `{}` right now: {e:?}. Keep editing the source.", f.name)),
        };
        let mut known: HashMap<String, Vec<Method>> = HashMap::new();
        let methods = drawn.as_ref().map_or_else(
            |_| Vec::new(),
            |d| {
                (0..d.nodes.len())
                    .map(|i| {
                        let (on, ty) = value_type(&l.files, text, d, i)?;
                        let found = known.entry(ty.clone()).or_insert_with(|| methods_of(&l.files, &ty)).clone();
                        (!found.is_empty()).then_some((on, found))
                    })
                    .collect()
            },
        );
        self.cache = Some(Cache { name: f.name.clone(), file: f.file.clone(), flow: drawn.clone(), methods: Arc::new(methods) });
        Some(drawn)
    }

    /// Apply a graphical edit of the selected function to the shared session.
    fn edit(&mut self, tx: &Transaction, done: String) {
        if let Some(b) = self.buffer.as_mut() {
            self.status = Some(match b.apply(tx, &mut self.editor) {
                Ok(()) => done,
                Err(e) => format!("Not changed: {e:?}"),
            });
        }
    }

    /// A session is needed to edit the manifest even before a function is
    /// picked.
    fn ensure_session(&mut self) {
        if self.buffer.is_some() {
            return;
        }
        if let Some(l) = &self.loaded {
            if let Some((first, _)) = l.files.first() {
                self.buffer = Some(CodegenBuffer::open(CodegenSession::open(&l.session_files()), first, &mut self.editor));
            }
        }
    }

    /// Add or remove a dependency in the shared session.
    fn change_dependency(&mut self, action: DepsAction) {
        self.ensure_session();
        self.commit_typing();
        self.refresh_texts();
        let l = match &self.loaded {
            Some(l) => l,
            None => return,
        };
        let manifest = match &l.manifest {
            Some(m) => m,
            None => return,
        };
        let planned = match &action {
            DepsAction::Add(dep, std_use) => {
                let declared = l.workspace.as_deref().is_some_and(|w| workspace_declares(w, &dep.name));
                let tx = set_dependency_std(MANIFEST, manifest, dep, declared, *std_use);
                Ok((tx, format!("Added `{}`. Save writes Cargo.toml.", dep.name)))
            }
            DepsAction::MakeStd => match l.files.iter().find(|(p, _)| p == "src/lib.rs") {
                Some((path, lib)) => {
                    let (new_manifest, new_lib) = make_std_opt_in(manifest, lib);
                    let edits = vec![FileEdit::new(MANIFEST, Some(manifest), Some(&new_manifest)), FileEdit::new(path, Some(lib), Some(&new_lib))];
                    Ok((Transaction::new("Make std opt-in", edits), "std is now opt-in. Save, then Check.".to_string()))
                }
                None => {
                    self.status = Some("Only a library (src/lib.rs) can be made no_std here.".to_string());
                    return;
                }
            },
            DepsAction::Remove(name) => {
                let sources: Vec<(&str, &str)> = l.files.iter().chain(&l.others).map(|(p, t)| (p.as_str(), t.as_str())).collect();
                remove_dependency(MANIFEST, manifest, name, &sources).map(|tx| (tx, format!("Removed `{name}`. Undo puts it back.")))
            }
        };
        match planned {
            Ok((tx, done)) => {
                self.edit(&tx, done);
                self.refresh_texts();
            }
            // The panel only offers Remove where this succeeds; a change
            // since then is the usual cause.
            Err(_) => self.status = Some("Not removed: something uses it now.".to_string()),
        }
    }

    /// The selected function's diagram and source, up to date with anything
    /// typed, for planning an edit against.
    fn current(&mut self) -> Option<(Arc<Flow>, String, String)> {
        self.commit_typing();
        let drawn = match self.diagram() {
            Some(Ok(f)) => f,
            _ => return None,
        };
        let (f, l) = (self.selected.as_ref()?, self.loaded.as_ref()?);
        let text = l.files.iter().find(|(p, _)| *p == f.file).map(|(_, t)| t.clone())?;
        Some((drawn, f.file.clone(), text))
    }

    /// Feed input `input` of node `node` from the variable `source`.
    fn rewire(&mut self, node: usize, input: usize, source: &str) {
        let (drawn, file, text) = match self.current() {
            Some(c) => c,
            None => return,
        };
        let operand = match drawn.nodes.get(node).and_then(|n| n.operands.get(input)).and_then(Option::as_ref) {
            Some(o) => o,
            None => {
                self.status = Some("Not wired: that input has no written type; edit it in the source.".to_string());
                return;
            }
        };
        let wanted = operand.ty.clone();
        match set_operand(&file, &text, operand, source) {
            Ok(tx) => self.edit(&tx, format!("Wired `{source}`. Undo takes it back.")),
            Err(EditError::UnknownSource { name }) => {
                self.status = Some(format!("Not wired: `{name}` is not a `{wanted}` value defined by that line; wires never convert."));
            }
            Err(e) => self.status = Some(format!("Not wired: {}", refusal(&e))),
        }
    }

    /// Add `todo!()` arms to the `match` drawn as `node`.
    fn add_arms(&mut self, node: usize) {
        let (drawn, file, text) = match self.current() {
            Some(c) => c,
            None => return,
        };
        match drawn.nodes.get(node).and_then(|n| n.missing.as_ref()) {
            Some(missing) => match add_arms(&file, &text, missing) {
                Ok(tx) => self.edit(&tx, "Added the missing arms as todo!().".to_string()),
                Err(e) => self.status = Some(format!("No arms added: {}", refusal(&e))),
            },
            None => self.status = Some("Every variant already has an arm.".to_string()),
        }
    }

    /// The statement to write for `dragged`, calling by the path this file
    /// needs.
    fn template_of(&self, dragged: &Dragged) -> Template {
        match dragged {
            Dragged::Block(t) => t.clone(),
            Dragged::Function(e) => {
                let here = self.selected.as_ref().is_some_and(|s| s.file == e.file);
                Template::Call(if here { e.name.clone() } else { format!("{}::{}", e.module, e.name) })
            }
        }
    }

    /// Add a block at `anchor`, the end of the body when `None`.
    fn insert(&mut self, template: Template, anchor: Option<Anchor>) {
        let (drawn, file, text) = match self.current() {
            Some(c) => c,
            None => return,
        };
        let files = match &self.loaded {
            Some(l) => &l.files,
            None => return,
        };
        match insert_at(&file, &text, files, &drawn, anchor.unwrap_or(drawn.append), &template) {
            Ok(tx) => {
                let tx = match self.std_rules() {
                    Some((needs, name)) => with_gate(tx, &name, &needs),
                    None => tx,
                };
                self.node = None;
                self.edit(&tx, "Added a block. Choose its values, or Undo.".to_string());
            }
            Err(e) => self.status = Some(format!("Not added: {}", refusal(&e))),
        }
    }

    /// Apply a change to a whole block, or say why not.
    fn block(&mut self, planned: Result<Transaction, BlockError>, done: &str) {
        match planned {
            Ok(tx) => {
                let tx = match self.std_rules() {
                    Some((needs, name)) => with_gate(tx, &name, &needs),
                    None => tx,
                };
                self.node = None;
                self.statement = None;
                self.edit(&tx, done.to_string());
                self.refresh_texts();
            }
            Err(e) => self.status = Some(block_refusal(&e)),
        }
    }

    /// What the canvas menu and the left panel can add.
    fn block_choices(&mut self) -> Vec<(String, Template)> {
        let plain = [
            ("let value", Template::Let),
            ("a + b", Template::Arithmetic('+')),
            ("a − b", Template::Arithmetic('-')),
            ("a × b", Template::Arithmetic('*')),
            ("a ÷ b", Template::Arithmetic('/')),
            ("if", Template::If),
            ("for loop", Template::For),
            ("while loop", Template::While),
            ("loop", Template::Loop),
            ("return", Template::Return),
        ];
        let matches = self.match_templates();
        plain.into_iter().map(|(n, t)| (n.to_string(), t)).chain(matches).collect()
    }

    /// A change picked from the menu of node `at`.
    fn menu(&mut self, at: usize, item: MenuItem) {
        let choices = self.block_choices();
        let methods = self.cache.as_ref().map(|c| Arc::clone(&c.methods));
        let (drawn, file, text) = match self.current() {
            Some(c) => c,
            None => return,
        };
        let node = match drawn.nodes.get(at) {
            Some(n) => n,
            None => return,
        };
        let start = block_ops::span(&drawn, at).map(|s| s.start);
        let template = |k: usize| choices.get(k).map(|c| c.1.clone());
        match item {
            MenuItem::AddBefore(k) => {
                if let (Some(t), Some(s)) = (template(k), start) {
                    self.insert(t, Some(Anchor::Before(s)));
                }
            }
            MenuItem::AddAfter(k) => {
                if let Some(t) = template(k) {
                    let value = node.insert_after.zip(start).is_some_and(|(a, s)| a == Anchor::Before(s));
                    self.insert(t, node.insert_after);
                    if value {
                        self.status = Some("The function's value stays last, so the block was added before it.".to_string());
                    }
                }
            }
            MenuItem::Method(k) => {
                let call = methods.as_ref().and_then(|m| m.get(at)?.as_ref()).and_then(|(on, found)| Some(found.get(k)?.call(on)));
                if let Some(call) = call {
                    self.insert(Template::Line(call), node.insert_after);
                }
            }
            MenuItem::Edit => {
                self.select_node(at, node);
                self.focus_statement = true;
            }
            MenuItem::Duplicate => self.block(block_ops::duplicate(&file, &text, &drawn, at), "Duplicated. Undo takes it back."),
            MenuItem::Delete => self.block(block_ops::delete(&file, &text, &drawn, at), "Deleted. Undo brings it back."),
            MenuItem::Earlier | MenuItem::Later => {
                let later = item == MenuItem::Later;
                let planned = block_ops::step_anchor(&drawn, at, later).and_then(|a| block_ops::move_to(&file, &text, &drawn, at, a));
                self.block(planned, "Moved. Undo takes it back.");
            }
        }
    }

    /// Where a block's hand-moved place is kept: it survives other edits.
    fn offset_key(&self, flow: &Flow, at: usize) -> Option<(String, String)> {
        let f = self.selected.as_ref()?;
        let text = &self.loaded.as_ref()?.files.iter().find(|(p, _)| *p == f.file)?.1;
        let written = |i: usize| block_ops::span(flow, i).and_then(|s| text.get(s)).unwrap_or("");
        let mine = written(at);
        let nth = (0..at).filter(|i| written(*i) == mine).count();
        (!mine.is_empty()).then(|| (format!("{}::{}", f.file, f.name), format!("{nth} {mine}")))
    }

    /// The diagram with hand-moved blocks, and the one in the hand, shifted.
    fn shifted(&self, flow: &Arc<Flow>) -> Arc<Flow> {
        let moved: Vec<(usize, egui::Vec2)> = (0..flow.nodes.len())
            .filter(|i| flow.nodes[*i].parent.is_none())
            .filter_map(|i| Some((i, *self.offsets.get(&self.offset_key(flow, i)?)?)))
            .chain(self.drag)
            .collect();
        if moved.is_empty() {
            return Arc::clone(flow);
        }
        let mut out = Flow::clone(flow);
        for (of, by) in moved {
            for i in 0..out.nodes.len() {
                if block_ops::within(flow, i, of) {
                    out.nodes[i].x += by.x;
                    out.nodes[i].y += by.y;
                }
            }
        }
        Arc::new(out)
    }

    /// Let go of the dragged block at `(x, y)` of the shown diagram. Onto
    /// another block or into braces moves its code; onto empty space moves
    /// only the picture.
    fn drop_block(&mut self, shown: &Flow, at: usize, x: f32, y: f32) {
        let by = match self.drag.take() {
            Some((i, by)) if i == at => by,
            _ => return,
        };
        let (drawn, file, text) = match self.current() {
            Some(c) => c,
            None => return,
        };
        // Look under the block in the hand.
        let mut under = shown.clone();
        for i in 0..under.nodes.len() {
            if block_ops::within(&drawn, i, at) {
                under.nodes[i].x = -1.0e9;
            }
        }
        let me = match drawn.nodes.get(at) {
            Some(n) => n,
            None => return,
        };
        let anchor = match under.at(x, y) {
            (Some(t), Some(a)) => match drawn.nodes[t].arms.get(a).and_then(|arm| arm.append) {
                Some(append) if me.parent != Some(t) || me.arm != a => Some(append),
                _ => None,
            },
            (Some(t), None) => block_ops::span(&drawn, t).and_then(|s| {
                let target = &under.nodes[t];
                match x < target.x + target.w / 2.0 {
                    true => Some(Anchor::Before(s.start)),
                    false => drawn.nodes[t].insert_after,
                }
            }),
            (None, _) => None,
        };
        match anchor {
            Some(anchor) => match block_ops::move_to(&file, &text, &drawn, at, anchor) {
                Err(BlockError::NowhereToGo) | Err(BlockError::IntoItself) => {}
                planned => {
                    // A block moved in the code starts again where it is drawn.
                    if let Some(key) = self.offset_key(&drawn, at) {
                        self.offsets.remove(&key);
                    }
                    self.block(planned, "Moved the code. Undo takes it back.");
                }
            },
            None => {
                if me.parent.is_none() {
                    if let Some(key) = self.offset_key(&drawn, at) {
                        *self.offsets.entry(key).or_default() += by;
                    }
                }
            }
        }
    }

    /// Write a new function, struct or enum and show it.
    fn create_item(&mut self, file: &str, item: NewItem) {
        self.ensure_session();
        self.commit_typing();
        self.refresh_texts();
        let text = match self.loaded.as_ref().and_then(|l| l.files.iter().find(|(p, _)| p == file)) {
            Some((_, t)) => t.clone(),
            None => return,
        };
        let tx = match create(file, &text, &item) {
            Ok(tx) => tx,
            Err(e) => {
                self.new.refused = Some(new_refusal(&e));
                return;
            }
        };
        self.edit(&tx, format!("Created `{}`. Save writes the file.", item.name()));
        self.refresh_texts();
        self.new.clear();
        let function = matches!(item, NewItem::Function { .. });
        let list = self.loaded.as_ref().map(|l| if function { &l.functions } else { &l.types });
        let entry = list.and_then(|list| list.iter().find(|e| e.file == file && e.name == item.name())).cloned();
        match entry {
            Some(e) if function => self.select(e),
            Some(e) => self.show_type(e),
            None => {}
        }
    }

    /// Show a struct or enum, its file open beside it.
    fn show_type(&mut self, entry: FnEntry) {
        self.ensure_session();
        self.commit_typing();
        let session = match self.buffer.take() {
            Some(b) => b.session().clone(),
            None => return,
        };
        self.buffer = Some(CodegenBuffer::open(session, &entry.file, &mut self.editor));
        self.selected = None;
        self.node = None;
        self.statement = None;
        self.shown_type = Some(entry);
        self.editor.set_hover_band(None);
    }

    /// Write the prelude holding exactly `choices`.
    fn apply_prelude(&mut self, choices: &[Choice]) {
        self.ensure_session();
        self.commit_typing();
        self.refresh_texts();
        let l = match &self.loaded {
            Some(l) => l,
            None => return,
        };
        match prelude_view::plan(&l.files, choices) {
            Ok(tx) if tx.edits.is_empty() => self.status = Some("The prelude already says this.".to_string()),
            Ok(tx) => {
                self.prelude.refused = None;
                self.edit(&tx, "Wrote the prelude. Save, then Check.".to_string());
                self.refresh_texts();
            }
            Err(e) => self.prelude.refused = Some(prelude_refusal(&e)),
        }
    }

    /// The `std` rules and the selected function, for a crate that has a
    /// `std` feature.
    fn std_rules(&self) -> Option<(Needs, String)> {
        let l = self.loaded.as_ref()?;
        let manifest = l.manifest.as_deref().filter(|m| has_std_feature(m))?;
        let gated = merge_items(l.items.iter()).std.gated;
        Some((Needs::of(manifest, gated), self.selected.as_ref()?.name.clone()))
    }

    /// Put the selected function, and its `std` imports, under the feature.
    fn gate(&mut self) {
        let (_, file, text) = match self.current() {
            Some(c) => c,
            None => return,
        };
        match self.std_rules().and_then(|(needs, name)| gate_function(&text, &name, &needs)) {
            Some(after) => {
                let tx = Transaction::new("Gate with std", vec![FileEdit::new(&file, Some(&text), Some(&after))]);
                self.edit(&tx, "Now built only with std. Run Check: its callers must be gated too.".to_string());
            }
            None => self.status = Some("Nothing to gate.".to_string()),
        }
    }

    /// Where a block goes after the selected one.
    fn after_selected(&self) -> Option<Anchor> {
        let flow = self.cache.as_ref().and_then(|c| c.flow.as_ref().ok());
        flow.zip(self.node).and_then(|(f, i)| f.nodes.get(i)).and_then(|n| n.insert_after)
    }

    /// Where a block dropped at a point of the diagram goes: into the arm
    /// under it, else after the statement under it.
    fn anchor_at(flow: &Flow, x: f32, y: f32) -> Option<Anchor> {
        let (node, arm) = flow.at(x, y);
        let mut at = node;
        if let Some((n, a)) = node.zip(arm) {
            if let Some(append) = flow.nodes[n].arms[a].append {
                return Some(append);
            }
        }
        while let Some(i) = at {
            if flow.nodes[i].insert_after.is_some() {
                return flow.nodes[i].insert_after;
            }
            at = flow.nodes[i].parent;
        }
        None
    }

    /// The `match` blocks that can be added: one per variable whose written
    /// type is an enum of the crate.
    fn match_templates(&mut self) -> Vec<(String, Template)> {
        let drawn = match self.diagram() {
            Some(Ok(f)) => f,
            _ => return Vec::new(),
        };
        let enums = match &self.loaded {
            Some(l) => merge_items(l.items.iter()).enums,
            None => return Vec::new(),
        };
        drawn
            .nodes
            .iter()
            .filter(|n| n.parent.is_none())
            .filter_map(|n| {
                let (on, ty) = (n.binds.clone()?, n.binds_ty.clone()?);
                let of = ty.trim_start_matches('&').trim().to_string();
                enums.contains_key(&of).then(|| (format!("match {on}"), Template::Match { on, of }))
            })
            .collect()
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

    fn toolbar(&mut self, ui: &mut egui::Ui, diagram: &Option<Result<Arc<Flow>, String>>) -> Option<CodegenRequest> {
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
            let ready = self.loaded.is_some() && self.checking.is_none() && !unsaved;
            let why = if unsaved { "Save first: cargo reads the files on disk" } else { "Open a crate first" };
            if ui.add_enabled(ready, button("Check")).on_hover_text("cargo check").on_disabled_hover_text(why).clicked() {
                self.run(None);
            }
            if ui.add_enabled(ready, button("Run tests")).on_hover_text("cargo test --release --lib").on_disabled_hover_text(why).clicked() {
                self.run(Some(Watch::Crate));
            }
            egui::ComboBox::from_id_salt("codegen_watch")
                .selected_text(format!("After save: {}", watch_name(&self.watch)))
                .show_ui(ui, |ui| {
                    for watch in [Watch::Off, Watch::Function, Watch::Module, Watch::Crate] {
                        let name = watch_name(&watch);
                        ui.selectable_value(&mut self.watch, watch, name);
                    }
                });
            let open = self.loaded.is_some();
            if ui.add_enabled(open, button(if self.new.open { "Close form" } else { "New…" })).on_hover_text("A function, struct or enum").clicked() {
                self.new.open = !self.new.open;
                self.prelude.open = false;
                self.deps.open = false;
            }
            if ui.add_enabled(open, button(if self.prelude.open { "Close prelude" } else { "Prelude…" })).on_hover_text("The crate's public API").clicked() {
                self.prelude.open = !self.prelude.open;
                self.prelude.invalidate();
                self.new.open = false;
                self.deps.open = false;
            }
            let has_manifest = self.loaded.as_ref().is_some_and(|l| l.manifest.is_some());
            let label = if self.deps.open { "Back to diagram" } else { "Dependencies…" };
            if ui.add_enabled(has_manifest, button(label)).on_disabled_hover_text("Open a crate with a Cargo.toml").clicked() {
                self.deps.open = !self.deps.open;
                self.deps.invalidate();
                self.new.open = false;
                self.prelude.open = false;
            }
            ui.separator();
            let drawable = matches!(diagram, Some(Ok(_))) && !self.deps.open;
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
                if let Some(word) = self.selected.as_ref().and_then(|f| self.marks.get(&format!("{}::{}", f.module, f.name))) {
                    ui.colored_label(mark_colour(word, &bugis::Ink::of_ui(ui)), format!("tests: {word}"))
                        .on_hover_text("A software-test result, not scientific verification or validation");
                }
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
        let mut add = None;
        let drawing = self.selected.is_some();
        let blocks = self.block_choices();
        let mut picked_type = None;
        let mut ask = false;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if drawing {
                ui.weak("Click to open, drag to call");
            }
            ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                for f in loaded.functions.iter().filter(|f| f.name.to_lowercase().contains(&wanted)) {
                    let on = self.selected.as_ref() == Some(f);
                    let mut name = egui::RichText::new(&f.name);
                    if self.file_fails(&f.file) {
                        name = name.color(ui.visuals().error_fg_color);
                    }
                    let mut button = egui::Button::selectable(on, name).sense(egui::Sense::click_and_drag());
                    if let Some(word) = self.marks.get(&format!("{}::{}", f.module, f.name)) {
                        button = button.right_text(egui::RichText::new(*word).size(type_scale::METADATA).color(mark_colour(word, &bugis::Ink::of_ui(ui))));
                    }
                    let item = ui.add(button).on_hover_text(format!("{} ({})", f.module, f.file));
                    if item.clicked() {
                        pick = Some(f.clone());
                    }
                    if item.drag_started() && drawing {
                        self.dragging = Some(Dragged::Function(f.clone()));
                    }
                }
            });
            ui.add_space(12.0);
            ui.label(egui::RichText::new("Types").size(type_scale::PROMINENT));
            ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                for t in loaded.types.iter().filter(|t| t.name.to_lowercase().contains(&wanted)) {
                    let on = self.shown_type.as_ref() == Some(t);
                    if ui.add(egui::Button::selectable(on, &t.name)).on_hover_text(format!("{} ({})", t.module, t.file)).clicked() {
                        picked_type = Some(t.clone());
                    }
                }
            });
            if self.asking.is_some() {
                ui.spinner();
                ui.weak("Asking the compiler…");
            } else if ui.add(button("Find macro-written")).on_hover_text("Ask the compiler for functions a macro writes; it builds the saved crate").clicked() {
                ask = true;
            }
            match &self.compiler {
                Some(Ok(found)) if found.is_empty() => {
                    ui.weak("No function is written by a macro.");
                }
                Some(Ok(found)) => {
                    for path in found {
                        ui.weak(path);
                    }
                }
                Some(Err(e)) => {
                    ui.colored_label(ui.visuals().warn_fg_color, e);
                }
                None => {}
            }
            if drawing {
                ui.add_space(12.0);
                ui.label(egui::RichText::new("Add a block").size(type_scale::PROMINENT));
                ui.weak("Drag onto a block or into an arm");
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                    for (name, template) in blocks.clone() {
                        let item = ui.add(button(&name).sense(egui::Sense::click_and_drag()));
                        if item.clicked() {
                            add = Some(template.clone());
                        }
                        if item.drag_started() {
                            self.dragging = Some(Dragged::Block(template));
                        }
                    }
                });
            }
            ui.add_space(16.0);
            ui.label(egui::RichText::new("Layout ideas: Scilab Xcos").size(type_scale::METADATA).weak())
                .on_hover_text("The palette, left-to-right diagrams and overview map follow ideas from Scilab's Xcos (Dassault Systèmes and the Scilab contributors, scilab.org). No Scilab code is used.");
        });
        if let Some(f) = pick {
            self.select(f);
        }
        if let Some(t) = picked_type {
            self.show_type(t);
        }
        if ask {
            self.ask_compiler();
        }
        if let Some(template) = add {
            self.insert(template, self.after_selected());
        }
    }

    fn inspector(&mut self, ui: &mut egui::Ui, diagram: &Option<Result<Arc<Flow>, String>>) {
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
                NodeKind::Block | NodeKind::Container | NodeKind::Result => node.subtitle.as_str(),
            };
            ui.weak(kind);
            if node.mutable {
                ui.label("Mutable: its wires are red and dashed.");
            }
            for warning in &node.warnings {
                ui.colored_label(ui.visuals().warn_fg_color, warning);
            }
            for e in flow.edges.iter().filter(|e| e.to == i && node.operands.get(e.port).is_some_and(Option::is_none)) {
                let port = node.inputs.get(e.port).map(String::as_str).unwrap_or("");
                ui.label(format!("{port}  ←  {}", flow.nodes[e.from].title));
            }
            if let Some(why) = &node.std {
                ui.colored_label(ui.visuals().warn_fg_color, format!("Needs std: {why}"));
            }
            self.operand_choices(ui, i, node);
            self.statement_box(ui, flow, i);
            if node.missing.is_some() && ui.add(button("Add missing arms")).on_hover_text("One todo!() arm per enum variant left out").clicked() {
                self.add_arms(i);
            }
            ui.separator();
        }
        self.check_results(ui);
        if let Some(f) = flow {
            if f.gated {
                ui.weak("This function is built only with std.");
            } else if let Some(why) = f.std.as_ref().filter(|_| self.std_rules().is_some()) {
                ui.colored_label(ui.visuals().warn_fg_color, format!("Needs std ({why}) but is not gated."));
                if ui.add(button("Gate with std")).on_hover_text("Adds #[cfg(feature = \"std\")] to the function and its std imports").clicked() {
                    self.gate();
                }
            }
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

    /// The selected block's code, editable in place.
    fn statement_box(&mut self, ui: &mut egui::Ui, flow: &Flow, at: usize) {
        let written = match (block_ops::span(flow, at), &self.selected, &self.loaded) {
            (Some(s), Some(f), Some(l)) => l.files.iter().find(|(p, _)| *p == f.file).and_then(|(_, t)| t.get(s)).map(str::to_string),
            _ => None,
        };
        let written = match written {
            Some(w) => w,
            None => return,
        };
        if !self.statement.as_ref().is_some_and(|(i, was, _)| *i == at && *was == written) {
            self.statement = Some((at, written.clone(), written.clone()));
        }
        let focus = std::mem::take(&mut self.focus_statement);
        let mut apply = None;
        if let Some((_, was, typed)) = &mut self.statement {
            let rows = typed.lines().count().clamp(1, 8);
            let response = ui.add(egui::TextEdit::multiline(typed).id_salt("codegen_statement").code_editor().desired_rows(rows).desired_width(f32::INFINITY));
            if focus {
                response.request_focus();
            }
            if ui.add_enabled(typed != was, button("Apply")).on_hover_text("Replace this block's code").clicked() {
                apply = Some(typed.clone());
            }
        }
        if let Some(with) = apply {
            if let Some((drawn, file, text)) = self.current() {
                self.block(block_ops::replace(&file, &text, &drawn, at, &with), "Changed. Undo takes it back.");
            }
        }
    }

    /// A struct or enum as a card.
    fn type_card(&self, ui: &mut egui::Ui, entry: &FnEntry) {
        let l = match &self.loaded {
            Some(l) => l,
            None => return,
        };
        let text = l.files.iter().find(|(p, _)| *p == entry.file).map(|(_, t)| t.as_str()).unwrap_or("");
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(egui::RichText::new(&entry.name).size(type_scale::SECTION_HEADING));
            ui.weak(&entry.module);
            ui.separator();
            for member in members(text, &entry.name).unwrap_or_default() {
                ui.label(egui::RichText::new(member).monospace());
            }
            let methods = methods_of(&l.files, &entry.name);
            if !methods.is_empty() {
                ui.separator();
                for m in methods {
                    ui.label(egui::RichText::new(m.label()).monospace().weak());
                }
            }
        });
    }

    /// The dependency manager in place of the diagram.
    fn dependencies(&mut self, ui: &mut egui::Ui) {
        self.refresh_texts();
        let l = match &self.loaded {
            Some(l) => l,
            None => return,
        };
        let manifest = match &l.manifest {
            Some(m) => m.clone(),
            None => return,
        };
        if self.deps.needs_rows() {
            self.deps.read_rows(manifest.clone(), l.files.iter().chain(&l.others).cloned().collect());
        }
        let context = DepsContext { manifest: &manifest, workspace: l.workspace.as_deref() };
        let deps = &mut self.deps;
        let mut action = None;
        egui::CentralPanel::default().show(ui, |ui| action = deps.ui(ui, &context));
        if let Some(action) = action {
            self.change_dependency(action);
            ui.ctx().request_repaint();
        }
    }

    /// A drop-down per settable input, offering only values of the same
    /// type that exist by that line.
    fn operand_choices(&mut self, ui: &mut egui::Ui, at: usize, node: &Node) {
        let mut pick = None;
        for (input, (name, operand)) in node.inputs.iter().zip(&node.operands).enumerate() {
            let operand = match operand {
                Some(o) => o,
                None => continue,
            };
            let name = if name == "?" { "value" } else { name.as_str() };
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(format!("{name} : {}", operand.ty)).monospace());
                egui::ComboBox::from_id_salt(("codegen_input", at, input)).selected_text(&operand.text).show_ui(ui, |ui| {
                    if operand.choices.is_empty() {
                        ui.weak("No value of this type is in scope");
                    }
                    for value in &operand.choices {
                        if ui.selectable_label(*value == operand.text, value).clicked() && *value != operand.text {
                            pick = Some((input, value.clone()));
                        }
                    }
                });
            });
        }
        if let Some((input, value)) = pick {
            self.rewire(at, input, &value);
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<CodegenRequest> {
        self.poll();
        if self.loading.is_some() || self.saving.is_some() || self.checking.is_some() {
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
        let mut drawn: Option<CanvasDrawn> = None;
        if self.deps.open {
            self.dependencies(ui);
            self.dragging = None;
            return request;
        }
        if self.new.open {
            let files: Vec<String> = loaded.files.iter().map(|(p, _)| p.clone()).filter(|p| !p.starts_with("src/prelude")).collect();
            let current = self.selected.as_ref().or(self.shown_type.as_ref()).map(|f| f.file.clone());
            let mut made = None;
            egui::CentralPanel::default().show(ui, |ui| made = self.new.ui(ui, &files, current.as_deref()));
            if let Some((file, item)) = made {
                self.create_item(&file, item);
                ui.ctx().request_repaint();
            }
            self.dragging = None;
            return request;
        }
        if self.prelude.open {
            let mut apply = None;
            egui::CentralPanel::default().show(ui, |ui| apply = self.prelude.ui(ui, &loaded.files));
            if let Some(choices) = apply {
                self.apply_prelude(&choices);
                ui.ctx().request_repaint();
            }
            self.dragging = None;
            return request;
        }
        if let Some(entry) = self.shown_type.clone() {
            egui::CentralPanel::default().show(ui, |ui| self.type_card(ui, &entry));
            self.dragging = None;
            return request;
        }
        let shown = match &diagram {
            Some(Ok(f)) => Some(self.shifted(f)),
            _ => None,
        };
        let extras = match &shown {
            Some(f) => {
                let ink = bugis::Ink::of_ui(ui);
                let tags = f
                    .nodes
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| n.subtitle == "ƒ this crate")
                    .filter_map(|(i, n)| {
                        let entry = loaded.functions.iter().find(|e| e.name == n.title)?;
                        let word = self.marks.get(&format!("{}::{}", entry.module, entry.name))?;
                        Some((i, (*word).to_string(), mark_colour(word, &ink)))
                    })
                    .collect();
                let methods = self.cache.as_ref().map_or_else(Vec::new, |c| {
                    c.methods.iter().map(|m| m.as_ref().map_or_else(Vec::new, |(_, found)| found.iter().map(Method::label).collect())).collect()
                });
                Extras { tags, blocks: self.block_choices().into_iter().map(|c| c.0).collect(), methods }
            }
            None => Extras::default(),
        };
        egui::CentralPanel::default().show(ui, |ui| match &diagram {
            Some(Ok(f)) => {
                let failing = self.failing_nodes(f);
                let view = shown.as_deref().unwrap_or(f);
                drawn = Some(canvas_ui(ui, view, &mut self.camera, self.node, &failing, &extras));
            }
            // Editing never blocks on analysis: the source stays editable.
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().warn_fg_color, e);
            }
            None => {
                ui.weak("Pick a function on the left.");
            }
        });
        if let (Some(d), Some(Ok(f))) = (drawn, &diagram) {
            if let Some((i, by)) = d.dragged {
                let so_far = self.drag.filter(|(at, _)| *at == i).map_or(egui::Vec2::ZERO, |(_, v)| v);
                self.drag = Some((i, so_far + by));
                ui.ctx().request_repaint();
            }
            if let Some(i) = d.dropped {
                let at = ui.input(|input| input.pointer.latest_pos());
                if let (Some(shown), Some(area), Some(p)) = (&shown, d.area, at) {
                    let (x, y) = to_diagram(&self.camera, area, p);
                    self.drop_block(shown, i, x, y);
                }
                self.drag = None;
                ui.ctx().request_repaint();
            }
            if let Some((i, item)) = d.menu {
                self.menu(i, item);
                ui.ctx().request_repaint();
            }
            if let Some(node) = d.clicked.and_then(|i| f.nodes.get(i).map(|n| (i, n))) {
                self.select_node(node.0, node.1);
                ui.ctx().request_repaint();
            }
            // A block dragged from the left panel and let go over the canvas.
            if self.dragging.is_some() && ui.input(|i| i.pointer.any_released()) {
                let at = ui.input(|i| i.pointer.latest_pos());
                if let (Some(dragged), Some(area), Some(at)) = (self.dragging.take(), d.area, at) {
                    if area.contains(at) {
                        let (x, y) = to_diagram(&self.camera, area, at);
                        let anchor = Self::anchor_at(shown.as_deref().unwrap_or(f), x, y);
                        let template = self.template_of(&dragged);
                        self.insert(template, anchor);
                        ui.ctx().request_repaint();
                    }
                }
            }
            if let Some((from, to, input)) = d.wired {
                let value = f.nodes.get(from).and_then(|n| n.binds.clone());
                if let Some(value) = value {
                    self.rewire(to, input, &value);
                }
                ui.ctx().request_repaint();
            }
            // Double-clicking a call to one of the crate's functions opens it.
            let callee = d.opened.and_then(|i| f.nodes.get(i)).filter(|n| n.subtitle == "ƒ this crate");
            if let Some(entry) = callee.and_then(|n| loaded.functions.iter().find(|e| e.name == n.title)) {
                self.select(entry.clone());
            }
        }
        if self.dragging.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            // Let go anywhere else: nothing happens.
            if ui.input(|i| i.pointer.any_released()) {
                self.dragging = None;
            }
        }
        request
    }
}

/// Whether cargo's path `reported` is the crate's `file`.
fn in_file(reported: &str, file: &str) -> bool {
    reported == file || reported.ends_with(&format!("/{file}"))
}

fn watch_name(watch: &Watch) -> &'static str {
    match watch {
        Watch::Off => "nothing",
        Watch::Function => "this function's tests",
        Watch::Module => "this module's tests",
        Watch::Crate => "all tests",
    }
}

fn block_refusal(e: &BlockError) -> String {
    match e {
        BlockError::NotAStatement => "There is no such block any more.".to_string(),
        BlockError::UsedBeforeDefined { name } => format!("Not moved: `{name}` would be used before it is defined there."),
        BlockError::UsersLeftBehind { name } => format!("Not moved: something that uses `{name}` would no longer see it."),
        BlockError::IntoItself => "A block cannot go inside itself.".to_string(),
        BlockError::NowhereToGo => "It cannot move further that way.".to_string(),
        BlockError::Parse { message } => format!("Not changed: it would not parse: {message}"),
    }
}

fn new_refusal(e: &NewItemError) -> String {
    match e {
        NewItemError::BadName { name } => format!("`{name}` is not a Rust name."),
        NewItemError::BadType { ty } if ty.is_empty() => "Every line needs a type, written `name: Type`.".to_string(),
        NewItemError::BadType { ty } => format!("`{ty}` is not a Rust type."),
        NewItemError::BadVariant { variant } => format!("`{variant}` is not a variant."),
        NewItemError::Repeated { name } => format!("`{name}` is listed twice."),
        NewItemError::Exists { name } => format!("The file already has `{name}`."),
        NewItemError::Parse { message } => format!("The file does not parse: {message}"),
    }
}

fn prelude_refusal(e: &ViewError) -> String {
    match e {
        ViewError::NotALibrary => "Only a library (src/lib.rs) has a prelude.".to_string(),
        ViewError::Handwritten { file } => format!("{file} was written by hand, so it is not overwritten."),
        ViewError::Missing { name, file } => format!("`{name}` is no longer in {file}."),
        ViewError::Gated { name } => format!("`{name}` is built only with a feature; a plain re-export would not compile."),
        ViewError::Collision { name } => format!("Two items are called `{name}` in one prelude module."),
    }
}

/// Why an edit was refused, in words.
fn refusal(e: &EditError) -> String {
    match e {
        EditError::TypeMismatch { from_ty, to_ty } => format!("a `{from_ty}` value cannot feed a `{to_ty}` input; wires never convert."),
        EditError::SourceAfterBlock { name } => format!("`{name}` is not defined yet at that line."),
        EditError::UnknownSource { name } => format!("`{name}` cannot be used there."),
        EditError::Parse { file, message } => format!("{file} would not parse: {message}"),
        EditError::NoSuchSlot { .. } | EditError::NoSuchBlock { .. } => "there is no such block any more.".to_string(),
        EditError::NotAnEnumMatch { .. } => "this is not a match on one of the crate's enums.".to_string(),
        EditError::FunctionNotFound { name } => format!("`{name}` is no longer in the file."),
    }
}

/// A toolbar button at BUGIS's size.
fn button(text: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(text).size(type_scale::BODY)).min_size(egui::vec2(40.0, type_scale::BUTTON_HEIGHT))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kovan_codegen::project::std_gate::StdUse;
    use kovan_codegen::project::test_run::{CompileError, TestOutcome};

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
        let blocks = |v: &mut CodegenView| match v.diagram() {
            Some(Ok(f)) => f.nodes.iter().filter(|n| n.kind == NodeKind::Block).count(),
            _ => 0,
        };
        assert_eq!(blocks(&mut view), 2);
        frame(&ctx, &mut view, 2, Vec::new());
        if let Some(b) = view.buffer.as_mut() {
            b.undo(&mut view.editor);
        }
        assert_eq!(blocks(&mut view), 1);
    }

    #[test]
    fn canvas_edits_go_through_the_session_and_undo() {
        let dir = fixture("edits");
        let src = "pub enum K { A, B }\nfn g(a: f64) -> f64 { a }\npub fn f(x: f64, y: f64, n: u32, k: K) -> f64 {\n    let v: f64 = g(x);\n    match k { K::A => {} }\n    v\n}\n";
        match std::fs::write(dir.join("src/kinetics.rs"), src) {
            Ok(()) => {}
            Err(e) => panic!("{e}"),
        }
        let ctx = egui::Context::default();
        let mut view = CodegenView::default();
        view.loaded = match load_crate(&dir) {
            Ok(l) => Some(l),
            Err(e) => panic!("{e}"),
        };
        let entry = match view.loaded.as_ref().and_then(|l| l.functions.iter().find(|e| e.name == "f").cloned()) {
            Some(e) => e,
            None => panic!("no f"),
        };
        view.select(entry);
        frame(&ctx, &mut view, 0, Vec::new());
        let text = |v: &CodegenView| v.buffer.as_ref().and_then(|b| b.session().text("src/kinetics.rs")).unwrap_or("").to_string();
        let find = |v: &mut CodegenView, title: &str| match v.diagram() {
            Some(Ok(d)) => match d.nodes.iter().position(|n| n.title.starts_with(title)) {
                Some(i) => (i, d.nodes[i].clone()),
                None => panic!("no {title}"),
            },
            _ => panic!("not drawn"),
        };
        let call_arg = |v: &mut CodegenView| find(v, "g").1.operands[0].as_ref().map(|o| o.text.clone());
        let call = find(&mut view, "g").0;
        view.rewire(call, 0, "n");
        assert_eq!(text(&view), src, "a u32 never feeds an f64");
        assert!(view.status.as_deref().is_some_and(|s| s.contains("wires never convert")), "{:?}", view.status);
        view.rewire(call, 0, "y");
        assert_eq!(text(&view), src.replace("g(x)", "g(y)"));
        assert_eq!(call_arg(&mut view).as_deref(), Some("y"));
        let matching = find(&mut view, "match k").0;
        view.add_arms(matching);
        assert!(text(&view).contains("K::B => todo!()"), "{}", text(&view));
        if let Some(b) = view.buffer.as_mut() {
            b.undo(&mut view.editor);
            b.undo(&mut view.editor);
        }
        assert_eq!(text(&view), src, "undo restores the bytes");
        assert_eq!(call_arg(&mut view).as_deref(), Some("x"));
    }

    #[test]
    fn a_dragged_block_inserts_one_statement_and_undo_removes_it() {
        let dir = fixture("drag");
        let src = "pub(crate) fn decay(x: f64) -> f64 {\n    x * 2.0\n}\n";
        match std::fs::write(dir.join("src/kinetics.rs"), src) {
            Ok(()) => {}
            Err(e) => panic!("{e}"),
        }
        let ctx = egui::Context::default();
        let mut view = CodegenView::default();
        view.loaded = match load_crate(&dir) {
            Ok(l) => Some(l),
            Err(e) => panic!("{e}"),
        };
        let find = |v: &CodegenView, name: &str| match v.loaded.as_ref().and_then(|l| l.functions.iter().find(|e| e.name == name).cloned()) {
            Some(e) => e,
            None => panic!("no {name}"),
        };
        let decay = find(&view, "decay");
        view.select(decay);
        frame(&ctx, &mut view, 0, Vec::new());
        // A function from another file is called by its full path.
        let top = find(&view, "top");
        let template = view.template_of(&Dragged::Function(top));
        assert_eq!(template, Template::Call("crate::top".to_string()));
        // Drag it in through the real canvas: let go over an empty part.
        view.dragging = Some(Dragged::Function(find(&view, "top")));
        let at = egui::pos2(600.0, 700.0);
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(&ctx, &mut view, 1, vec![egui::Event::PointerMoved(at), button(true)]);
        frame(&ctx, &mut view, 2, vec![button(false)]);
        let text = |v: &CodegenView| v.buffer.as_ref().and_then(|b| b.session().text("src/kinetics.rs")).unwrap_or("").to_string();
        assert_eq!(text(&view), src.replace("    x * 2.0", "    crate::top();\n    x * 2.0"));
        assert!(view.dragging.is_none());
        if let Some(b) = view.buffer.as_mut() {
            b.undo(&mut view.editor);
        }
        assert_eq!(text(&view), src);
    }

    #[test]
    fn a_failing_check_marks_the_function_and_never_blocks_editing() {
        use kovan_codegen::project::test_run::CompileError;
        let dir = fixture("check");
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
        let error = CompileError { file: "src/kinetics.rs".to_string(), line: 1, message: "mismatched types".to_string() };
        let slot = Arc::new(RwLock::new(Some((Ok(RunReport { errors: vec![error], outcomes: Vec::new() }), false, HashMap::new()))));
        view.checking = Some((slot, false));
        frame(&ctx, &mut view, 1, Vec::new());
        assert!(view.file_fails("src/kinetics.rs") && !view.file_fails("src/lib.rs"));
        let failing = match view.diagram() {
            Some(Ok(d)) => view.failing_nodes(&d),
            _ => panic!("still drawn"),
        };
        assert!(!failing.is_empty());
        // Editing carries on, and the old result goes.
        match view.buffer.as_mut().map(|b| b.session_mut().edit_text("src/kinetics.rs", "pub(crate) fn decay(x: f64) -> f64 { x }\n")) {
            Some(Ok(())) => {}
            other => panic!("edit refused: {other:?}"),
        }
        frame(&ctx, &mut view, 2, Vec::new());
        assert!(!view.file_fails("src/kinetics.rs"), "stale results are dropped");
    }

    fn with_manifest(name: &str) -> (PathBuf, CodegenView) {
        let dir = fixture(name);
        for (p, t) in [
            ("Cargo.toml", "[workspace]\n\n[workspace.dependencies]\nuom = \"0.38\"\n"),
            ("member/Cargo.toml", "[package]\nname = \"member\"\n\n[dependencies]\n# kept\nrand = \"0.9\"\nidle = \"1\"\n"),
            ("member/src/lib.rs", "pub fn f() {}\n"),
            ("member/tests/t.rs", "use rand::Rng;\n"),
        ] {
            let path = dir.join(p);
            match std::fs::create_dir_all(path.parent().unwrap_or(&dir)).and_then(|_| std::fs::write(&path, t)) {
                Ok(()) => {}
                Err(e) => panic!("fixture: {e}"),
            }
        }
        let mut view = CodegenView::default();
        view.loaded = match load_crate(&dir.join("member")) {
            Ok(l) => Some(l),
            Err(e) => panic!("{e}"),
        };
        (dir, view)
    }

    static FETCHED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn fake(url: &str) -> Result<String, String> {
        FETCHED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(if url.ends_with("/versions") {
            r#"{"versions":[{"num":"2.0.1","yanked":false}]}"#.to_string()
        } else {
            r#"{"crates":[{"name":"thing","max_stable_version":"2.0.1"}]}"#.to_string()
        })
    }

    #[test]
    fn nothing_is_fetched_until_the_network_is_allowed() {
        use std::sync::atomic::Ordering::SeqCst;
        let (_dir, mut view) = with_manifest("network");
        view.deps = DepsPanel::with_fetch(fake);
        view.deps.open = true;
        view.deps.query = "thing".to_string();
        let ctx = egui::Context::default();
        let context = DepsContext { manifest: "[dependencies]\n", workspace: None };
        view.deps.search();
        assert_eq!(view.deps.choose("thing", &context), None);
        frame(&ctx, &mut view, 0, Vec::new());
        assert_eq!(FETCHED.load(SeqCst), 0);
        assert!(!view.deps.allowed, "off by default");
        view.deps.allowed = true;
        assert_eq!(view.deps.choose("thing", &context), None);
        let mut n = 1;
        let added = |v: &CodegenView| v.buffer.as_ref().and_then(|b| b.session().text(MANIFEST)).is_some_and(|m| m.contains("thing = \"2.0.1\""));
        while !added(&view) && n < 400 {
            frame(&ctx, &mut view, n, Vec::new());
            std::thread::sleep(std::time::Duration::from_millis(5));
            n += 1;
        }
        assert_eq!(FETCHED.load(SeqCst), 1);
        assert!(added(&view), "{:?}", view.status);
    }

    fn dependency(name: &str) -> DepsAction {
        let dep = kovan_codegen::project::cargo_manifest::Dependency { name: name.to_string(), version: "1.2.3".to_string(), features: Vec::new() };
        DepsAction::Add(dep, StdUse::Plain)
    }

    #[test]
    fn a_dropped_call_to_a_gated_function_gates_the_caller_in_one_undo() {
        let (dir, _) = with_manifest("gate");
        let lib = "pub fn f() {\n}\n\n#[cfg(feature = \"std\")]\npub fn log() {\n    println!(\"x\");\n}\n";
        match std::fs::write(dir.join("member/src/lib.rs"), lib) {
            Ok(()) => {}
            Err(e) => panic!("{e}"),
        }
        let mut view = CodegenView::default();
        view.loaded = match load_crate(&dir.join("member")) {
            Ok(l) => Some(l),
            Err(e) => panic!("{e}"),
        };
        // Making std opt-in is what lets gating apply.
        view.change_dependency(DepsAction::MakeStd);
        assert!(manifest(&view).contains("std = []"));
        let text = |v: &CodegenView| v.buffer.as_ref().and_then(|b| b.session().text("src/lib.rs")).unwrap_or("").to_string();
        let opted = text(&view);
        assert!(opted.starts_with("#![cfg_attr(not(any(feature = \"std\", test)), no_std)]\n"), "{opted}");
        let find = |v: &CodegenView, name: &str| match v.loaded.as_ref().and_then(|l| l.functions.iter().find(|e| e.name == name).cloned()) {
            Some(e) => e,
            None => panic!("no {name}"),
        };
        let f = find(&view, "f");
        view.select(f);
        view.insert(Template::Call("log".to_string()), None);
        assert!(text(&view).contains("#[cfg(feature = \"std\")]\npub fn f() {\n    log();\n}"), "{}", text(&view));
        match view.diagram() {
            Some(Ok(d)) => {
                assert!(d.gated);
                assert_eq!(d.nodes.iter().find_map(|n| n.std.clone()).as_deref(), Some("log()"));
            }
            _ => panic!("not drawn"),
        }
        if let Some(b) = view.buffer.as_mut() {
            b.undo(&mut view.editor);
        }
        assert_eq!(text(&view), opted, "one undo removes the call and the gate");
    }

    const BLOCKS: &str = "pub struct Cell { pub v: f64 }\nimpl Cell {\n    pub fn volume(&self) -> f64 { self.v }\n}\npub fn f(c: &Cell) {\n    let a: f64 = 1.0;\n    let b: f64 = 2.0;\n}\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn t() { f(&Cell { v: 1.0 }); }\n}\n";

    fn blocks_view(name: &str) -> (PathBuf, CodegenView) {
        let (dir, _) = with_manifest(name);
        match std::fs::write(dir.join("member/src/lib.rs"), BLOCKS) {
            Ok(()) => {}
            Err(e) => panic!("{e}"),
        }
        let mut view = CodegenView::default();
        view.loaded = match load_crate(&dir.join("member")) {
            Ok(l) => Some(l),
            Err(e) => panic!("{e}"),
        };
        let f = view.loaded.as_ref().and_then(|l| l.functions.iter().find(|e| e.name == "f").cloned());
        match f {
            Some(f) => view.select(f),
            None => panic!("no f"),
        }
        (dir, view)
    }

    fn lib(view: &CodegenView) -> String {
        view.buffer.as_ref().and_then(|b| b.session().text("src/lib.rs")).unwrap_or("").to_string()
    }

    fn node_of(view: &mut CodegenView, binds: &str) -> usize {
        match view.diagram() {
            Some(Ok(d)) => match d.nodes.iter().position(|n| n.binds.as_deref() == Some(binds)) {
                Some(i) => i,
                None => panic!("no {binds}"),
            },
            _ => panic!("not drawn"),
        }
    }

    fn undo(view: &mut CodegenView) {
        if let Some(b) = view.buffer.as_mut() {
            b.undo(&mut view.editor);
        }
        view.refresh_texts();
    }

    #[test]
    fn the_block_menu_edits_the_source_one_undo_at_a_time() {
        let (_dir, mut view) = blocks_view("menu");
        let b = node_of(&mut view, "b");
        view.menu(b, MenuItem::Earlier);
        assert!(lib(&view).contains("let b: f64 = 2.0;\n    let a"), "{:?}", view.status);
        undo(&mut view);
        let a = node_of(&mut view, "a");
        view.menu(a, MenuItem::Duplicate);
        assert_eq!(lib(&view).matches("let a: f64 = 1.0;").count(), 2);
        undo(&mut view);
        let a = node_of(&mut view, "a");
        view.menu(a, MenuItem::Delete);
        assert!(!lib(&view).contains("let a"));
        undo(&mut view);
        let b = node_of(&mut view, "b");
        view.menu(b, MenuItem::AddBefore(0));
        assert!(lib(&view).contains("= todo!();\n    let b"), "{}", lib(&view));
        undo(&mut view);
        // The reference parameter offers the struct's method.
        let c = node_of(&mut view, "c");
        view.menu(c, MenuItem::Method(0));
        assert!(lib(&view).contains("let volume: f64 = c.volume();\n}"), "{}", lib(&view));
        undo(&mut view);
        assert_eq!(lib(&view), BLOCKS);
    }

    #[test]
    fn a_dropped_block_moves_code_onto_a_block_and_only_the_picture_elsewhere() {
        let (_dir, mut view) = blocks_view("drop");
        let drawn = match view.diagram() {
            Some(Ok(d)) => d,
            _ => panic!("not drawn"),
        };
        let (a, b) = (node_of(&mut view, "a"), node_of(&mut view, "b"));
        view.drag = Some((b, egui::vec2(0.0, 500.0)));
        let shown = view.shifted(&drawn);
        assert_eq!(shown.nodes[b].y, drawn.nodes[b].y + 500.0);
        view.drop_block(&shown, b, shown.nodes[b].x, shown.nodes[b].y);
        assert_eq!(lib(&view), BLOCKS, "empty space moves no code");
        assert_eq!(view.shifted(&drawn).nodes[b].y, drawn.nodes[b].y + 500.0, "and the block stays put");
        let target = drawn.nodes[a].clone();
        view.drag = Some((b, egui::vec2(1.0, 0.0)));
        let shown = view.shifted(&drawn);
        view.drop_block(&shown, b, target.x + 2.0, target.y + 2.0);
        assert!(lib(&view).contains("let b: f64 = 2.0;\n    let a"), "{:?}", view.status);
    }

    #[test]
    fn created_items_and_the_prelude_go_through_the_session() {
        let (_dir, mut view) = blocks_view("create");
        view.create_item("src/lib.rs", NewItem::Function { name: "g".to_string(), params: Vec::new(), ret: "u8".to_string() });
        assert_eq!(view.selected.as_ref().map(|f| f.name.as_str()), Some("g"), "{:?}", view.new.refused);
        assert!(lib(&view).contains("fn test_g()"));
        view.create_item("src/lib.rs", NewItem::Enum { name: "Shape".to_string(), variants: vec!["Slab".to_string()] });
        assert_eq!(view.shown_type.as_ref().map(|t| t.name.as_str()), Some("Shape"));
        view.create_item("src/lib.rs", NewItem::Struct { name: "Shape".to_string(), fields: Vec::new() });
        assert_eq!(view.new.refused.as_deref(), Some("The file already has `Shape`."));
        let choices: Vec<Choice> = super::super::codegen_prelude::rows(&view.loaded.as_ref().map(|l| l.files.clone()).unwrap_or_default())
            .into_iter()
            .filter(|r| r.choice.name == "Cell")
            .map(|r| r.choice)
            .collect();
        view.apply_prelude(&choices);
        let has = |v: &CodegenView, p: &str| v.loaded.as_ref().is_some_and(|l| l.files.iter().any(|(f, _)| f == p));
        assert!(has(&view, "src/prelude.rs"), "{:?}", view.prelude.refused);
        undo(&mut view);
        assert!(!has(&view, "src/prelude.rs"), "undo takes the new file away");
    }

    #[test]
    fn a_run_marks_each_function_and_the_calls_to_it() {
        let files = vec![("src/lib.rs".to_string(), format!("{BLOCKS}pub fn alone() {{}}\n"))];
        let outcome = |passed| RunReport { errors: Vec::new(), outcomes: vec![TestOutcome { name: "tests::t".to_string(), passed: Some(passed) }] };
        let marks = marks_of(&files, &outcome(true), true);
        assert_eq!(marks.get("crate::f"), Some(&"passes"));
        assert_eq!(marks.get("crate::alone"), Some(&"no test"));
        assert_eq!(marks_of(&files, &outcome(false), true).get("crate::f"), Some(&"fails"));
        let broken = RunReport { errors: vec![CompileError { file: "src/lib.rs".to_string(), line: 1, message: "x".to_string() }], outcomes: Vec::new() };
        assert_eq!(marks_of(&files, &broken, false).get("crate::f"), Some(&"error"));
        assert!(marks_of(&files, &RunReport { errors: Vec::new(), outcomes: Vec::new() }, false).is_empty(), "a check alone says nothing about tests");
    }

    fn manifest(view: &CodegenView) -> String {
        view.buffer.as_ref().and_then(|b| b.session().text(MANIFEST)).unwrap_or("").to_string()
    }

    #[test]
    fn adding_and_removing_a_dependency_goes_through_the_session_and_undoes() {
        let (dir, mut view) = with_manifest("deps");
        let before = view.loaded.as_ref().and_then(|l| l.manifest.clone()).unwrap_or_default();
        view.change_dependency(dependency("extra"));
        view.change_dependency(DepsAction::Remove("idle".to_string()));
        let now = manifest(&view);
        assert_eq!(now, before.replace("idle = \"1\"\n", "extra = \"1.2.3\"\n"));
        assert!(view.has_unsaved());
        if let Some(b) = view.buffer.as_mut() {
            b.undo(&mut view.editor);
            b.undo(&mut view.editor);
        }
        assert_eq!(manifest(&view), before, "undo restores the bytes");
        view.change_dependency(dependency("extra"));
        view.save();
        let ctx = egui::Context::default();
        let mut n = 0;
        while view.saving.is_some() && n < 400 {
            frame(&ctx, &mut view, n, Vec::new());
            std::thread::sleep(std::time::Duration::from_millis(5));
            n += 1;
        }
        match std::fs::read_to_string(dir.join("member/Cargo.toml")) {
            Ok(t) => assert!(t.contains("# kept") && t.contains("extra = \"1.2.3\""), "{t}"),
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn a_workspace_crate_is_added_as_workspace_true() {
        let (_dir, mut view) = with_manifest("workspace");
        view.change_dependency(dependency("uom"));
        assert!(manifest(&view).contains("uom.workspace = true\n"), "{}", manifest(&view));
        // And the panel needs no network for it.
        let loaded = view.loaded.as_ref().map(|l| (l.workspace.clone(), l.manifest.clone()));
        let (workspace, _) = loaded.unwrap_or_default();
        let context = DepsContext { manifest: "[dependencies]\n", workspace: workspace.as_deref() };
        assert!(matches!(view.deps.choose("uom", &context), Some(DepsAction::Add(_, StdUse::Plain))));
    }

    #[test]
    fn removal_is_disabled_while_the_crate_is_used() {
        let (_dir, mut view) = with_manifest("used");
        view.deps.open = true;
        let ctx = egui::Context::default();
        let mut n = 0;
        while view.deps.rows().is_none() && n < 400 {
            frame(&ctx, &mut view, n, Vec::new());
            std::thread::sleep(std::time::Duration::from_millis(5));
            n += 1;
        }
        let kept: Vec<(String, bool)> = view.deps.rows().unwrap_or(&[]).iter().map(|r| (r.listed.name.clone(), r.kept.is_some())).collect();
        assert_eq!(kept, [("rand".to_string(), true), ("idle".to_string(), false)], "a test uses rand");
        let before = view.loaded.as_ref().and_then(|l| l.manifest.clone()).unwrap_or_default();
        view.change_dependency(DepsAction::Remove("rand".to_string()));
        assert_eq!(manifest(&view), before);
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
