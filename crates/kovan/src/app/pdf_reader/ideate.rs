// SPDX-License-Identifier: AGPL-3.0-only
//! **Ideate** (GitHub #2104): the reader's place for creating knowledge in
//! the context of the paper being read and managing its connections.
//!
//! The maintainer's choices (2026-12-18): a prominent **Ideate** button on
//! the PDF reader's toolbar, opening a full hub for the paper that is open.
//! The hub has three parts:
//!
//! - **Connections**: every relation touching the paper. Each row has the
//!   grouped kind dropdown (#2094), **Go to**, and **Delete**, which asks
//!   first. These are the rows of the Connections window
//!   ([`super::connection_row_ui`]).
//! - **Connect to…**: the fuzzy finder of the annotation form's "This is
//!   important for…" ([`super::concept_finder_ui`]), with **Create concept**
//!   when nothing fits and a chosen relation kind (no default, as #2104
//!   decided). It writes with `relation::add_connection_with_session`.
//! - **Concepts**: create a top-level concept (the form's
//!   [`super::create_concept`]); rename or delete a concept the paper is
//!   connected to or filed under, through `kovan_notes::concept_ops`, the
//!   Mindmap's operations. Delete shows the plan's counts (concepts,
//!   connections, files) and asks first; the concept's connections are
//!   deleted with it (gh:#2146).
//!
//! Nothing here is a new schema or a second writer: every write is one of
//! the existing operations. What this module adds is the window and
//! [`IdeateState`].

use eframe::egui;

use crate::entity::EntityKind;
use crate::index::KnowledgeIndex;
use crate::relation::{self, RelationKind};
use crate::root::KovanRoot;
use crate::session::PaperSession;

use super::theme;
use super::{concept_finder_ui, connection_row_ui, create_concept, ConnectionRowAction, PdfReaderState};

/// A concept the hub can rename or delete: `(path, kind, name)`.
pub(super) type ConceptRef = (String, EntityKind, String);

/// The Ideate window's state.
#[derive(Debug, Default)]
pub(super) struct IdeateState {
    /// The window is open.
    pub(super) open: bool,
    /// Connect to…: the finder's query.
    pub(super) query: String,
    /// Connect to…: the node picked, `(node, label)`.
    pub(super) picked: Option<(String, String)>,
    /// Connect to…: the relation kind chosen. No default.
    pub(super) kind: Option<RelationKind>,
    /// A connection whose Delete was pressed: `(relation id, label)`.
    pub(super) confirm_delete: Option<(String, String)>,
    /// Concepts: the name typed for a new concept.
    pub(super) new_concept: String,
    /// A concept being renamed, with the name typed so far.
    pub(super) rename: Option<(ConceptRef, String)>,
    /// A concept whose Delete was pressed.
    pub(super) delete_concept: Option<ConceptRef>,
    /// The last operation's outcome.
    pub(super) message: String,
}

/// Connect `source` to `target` as `kind`, through the one relation
/// writer. Returns the message to show.
pub(super) fn connect(
    root: &KovanRoot,
    session: Option<&mut PaperSession>,
    source: &str,
    (target, label): &(String, String),
    kind: RelationKind,
) -> Result<String, String> {
    match relation::add_connection_with_session(root, session, source, target, kind) {
        Ok(_) => Ok(format!("Connected to {label}.")),
        Err(e) => Err(format!("could not connect: {e}")),
    }
}

/// Rename or delete the concept at `path`, the Mindmap's way
/// (`concept_ops::plan_with_session` then `apply_with_session`). Returns
/// the plan's summary.
pub(super) fn concept_op(
    root: &KovanRoot,
    index: &KnowledgeIndex,
    mut session: Option<&mut PaperSession>,
    path: &str,
    kind: EntityKind,
    op: &crate::concept_ops::ConceptOp,
) -> Result<String, String> {
    let plan = match crate::concept_ops::plan_with_session(root, index, path, kind, op, session.as_deref()) {
        Ok(p) => p,
        Err(e) => return Err(format!("could not do that: {e}")),
    };
    match crate::concept_ops::apply_with_session(&plan, session.as_deref_mut()) {
        Ok(()) => Ok(plan.summary()),
        Err(e) => Err(format!("could not do that: {e}")),
    }
}

/// The concepts the hub offers to rename or delete for the paper
/// `citekey`: those it is filed under, then those it is connected to, in
/// that order and without repeats; only concepts the index knows.
pub(super) fn paper_concepts(index: &KnowledgeIndex, citekey: &str, connected: &[relation::UserRelation]) -> Vec<ConceptRef> {
    let node = crate::graph::paper_node(citekey);
    let mut paths: Vec<(String, Option<EntityKind>)> = Vec::new();
    if let Some(p) = index.papers.iter().find(|p| p.citekey == citekey) {
        paths.extend(p.topics.iter().map(|t| (t.clone(), Some(EntityKind::Topic))));
        paths.extend(p.projects.iter().map(|t| (t.clone(), Some(EntityKind::Project))));
    }
    for rel in connected {
        let (_, other) = super::relation_other_end(rel, &node);
        if let Some(path) = other.strip_prefix("collection:") {
            paths.push((path.to_string(), None));
        }
    }
    let mut out: Vec<ConceptRef> = Vec::new();
    for (path, kind) in paths {
        let found = index.collections.iter().find(|c| c.path == path && kind.is_none_or(|k| c.kind == k));
        if let Some(c) = found {
            if !out.iter().any(|(p, k, _)| *p == c.path && *k == c.kind) {
                out.push((c.path.clone(), c.kind, c.name.clone()));
            }
        }
    }
    out
}

impl PdfReaderState {
    /// Open or close the Ideate window (its toolbar button).
    pub(super) fn toggle_ideate(&mut self) {
        self.ideate.open = !self.ideate.open;
    }

    /// Whether the Ideate window is open.
    #[cfg(test)]
    pub(super) fn ideate_open(&self) -> bool {
        self.ideate.open
    }

    /// Draw the Ideate window for the open paper, if it is open. A write
    /// that changes the library's concepts sets `knowledge_changed`, for
    /// the app to rebuild its index.
    ///
    /// GUI drawing code, exempt from the reaching-test rule; its writes are
    /// [`connect`], [`concept_op`] and [`create_concept`], tested in
    /// `ideate_connects_creates_renames_and_deletes`, and the window is
    /// drawn by `the_ideate_window_draws_and_fits`.
    pub(super) fn ideate_ui(
        &mut self,
        ctx: &egui::Context,
        root_index: Option<(&KovanRoot, &KnowledgeIndex)>,
        mut active_paper: Option<&mut PaperSession>,
    ) {
        if !self.ideate.open {
            return;
        }
        let mut open = true;
        let citekey = active_paper.as_ref().map(|s| s.citekey().to_string());
        // The picker window (it shrinks, rows wrap), opened taller than a
        // picker's 420 pt so all three parts show: capped by the screen.
        let tall = (ctx.content_rect().height() - 40.0).clamp(200.0, 680.0);
        crate::mindmap::picker_window("Ideate", ctx)
            .default_height(tall)
            .open(&mut open)
            .show(ctx, |ui| {
            theme::reading_style(ui);
            let (Some((root, index)), Some(citekey)) = (root_index, citekey.clone()) else {
                ui.label(theme::supporting(
                    "Ideate works on a paper in your Kovan folder. Ingest this PDF, or open a paper from the Wiki.",
                ));
                return;
            };
            let node = crate::graph::paper_node(&citekey);
            egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                ui.label(theme::section_heading(format!("Ideate on {citekey}")));
                if !self.ideate.message.is_empty() {
                    ui.add(egui::Label::new(self.ideate.message.clone()).wrap());
                }

                // ── Connections ─────────────────────────────────────────
                ui.add_space(6.0);
                ui.label(theme::prominent("Connections"));
                let conns = relation::connections(root, index, &node);
                if conns.is_empty() {
                    ui.label(theme::supporting("Not connected to anything yet."));
                }
                for rel in &conns {
                    if let Some((id, label)) = self.ideate.confirm_delete.clone().filter(|(id, _)| *id == rel.id) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("Delete the connection {label}?"));
                            if ui.add(theme::button("Delete")).clicked() {
                                self.ideate.message = match relation::delete_connection_with_session(root, active_paper.as_deref_mut(), &id) {
                                    Ok(()) => "Connection deleted.".to_string(),
                                    Err(e) => format!("could not delete the connection: {e}"),
                                };
                                self.ideate.confirm_delete = None;
                                self.session_reloaded = true;
                            }
                            if ui.add(theme::button("Cancel")).clicked() {
                                self.ideate.confirm_delete = None;
                            }
                        });
                        continue;
                    }
                    match connection_row_ui(ui, index, &node, rel) {
                        ConnectionRowAction::None => {}
                        ConnectionRowAction::Kind(kind) => {
                            match relation::edit_connection_with_session(root, active_paper.as_deref_mut(), &rel.id, None, Some(kind)) {
                                Ok(_) => {}
                                Err(e) => self.ideate.message = format!("could not edit the connection: {e}"),
                            }
                            self.session_reloaded = true;
                        }
                        ConnectionRowAction::GoTo(dest) => self.go_to = Some(dest),
                        ConnectionRowAction::Delete(label) => self.ideate.confirm_delete = Some((rel.id.clone(), label)),
                    }
                }

                // ── Connect to… ─────────────────────────────────────────
                ui.add_space(10.0);
                ui.label(theme::prominent("Connect to\u{2026}"));
                let st = &mut self.ideate;
                let created = concept_finder_ui(
                    ui,
                    "ideate-kind",
                    &mut st.query,
                    &mut st.picked,
                    &mut st.kind,
                    Some((root, index)),
                    "a concept, paper or artifact",
                );
                match created {
                    Some(Ok(pick)) => {
                        st.picked = Some(pick);
                        self.knowledge_changed = true;
                    }
                    Some(Err(e)) => st.message = e,
                    None => {}
                }
                let st = &mut self.ideate;
                if let Some(picked) = st.picked.clone() {
                    let ready = st.kind.is_some();
                    if ui
                        .add_enabled(ready, theme::primary_button(ui, "Connect"))
                        .on_disabled_hover_text("Choose the relation first")
                        .clicked()
                    {
                        if let Some(kind) = st.kind {
                            st.message = match connect(root, active_paper.as_deref_mut(), &node, &picked, kind) {
                                Ok(m) => {
                                    st.picked = None;
                                    st.kind = None;
                                    st.query.clear();
                                    m
                                }
                                Err(e) => e,
                            };
                            self.session_reloaded = true;
                        }
                    }
                }

                // ── Concepts ────────────────────────────────────────────
                ui.add_space(10.0);
                ui.label(theme::prominent("Concepts"));
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.ideate.new_concept).hint_text("new concept name").desired_width(220.0));
                    let named = !self.ideate.new_concept.trim().is_empty();
                    if ui.add_enabled(named, theme::button("Create concept")).clicked() {
                        self.ideate.message = match create_concept(root, index, &self.ideate.new_concept) {
                            Ok((_, name)) => {
                                self.ideate.new_concept.clear();
                                self.knowledge_changed = true;
                                format!("Concept \u{201c}{name}\u{201d} is on your Concept Map. Connect to it above.")
                            }
                            Err(e) => e,
                        };
                    }
                });
                let concepts = paper_concepts(index, &citekey, &conns);
                if concepts.is_empty() {
                    ui.label(theme::supporting("This paper is not filed under or connected to a concept yet."));
                }
                for c in concepts {
                    self.concept_row_ui(ui, root, index, active_paper.as_deref_mut(), c);
                }
            });
        });
        if !open {
            self.ideate.open = false;
        }
    }

    /// One concept in the hub: Rename… (in place) and Delete… (with the
    /// plan's counts, asked first). GUI drawing; its writes are
    /// [`concept_op`].
    fn concept_row_ui(
        &mut self,
        ui: &mut egui::Ui,
        root: &KovanRoot,
        index: &KnowledgeIndex,
        mut session: Option<&mut PaperSession>,
        c: ConceptRef,
    ) {
        use crate::concept_ops::ConceptOp;
        let (path, kind, name) = c.clone();
        let mut run = |me: &mut Self, op: ConceptOp| {
            me.ideate.message = match concept_op(root, index, session.as_deref_mut(), &path, kind, &op) {
                Ok(m) => {
                    me.knowledge_changed = true;
                    me.session_reloaded = true;
                    m
                }
                Err(e) => e,
            };
        };
        if let Some((target, text)) = self.ideate.rename.clone().filter(|(t, _)| *t == c) {
            let mut text = text;
            let mut done = None;
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Rename {name} to"));
                ui.add(egui::TextEdit::singleline(&mut text).desired_width(200.0));
                if ui.add_enabled(!text.trim().is_empty(), theme::button("Rename")).clicked() {
                    done = Some(true);
                }
                if ui.add(theme::button("Cancel")).clicked() {
                    done = Some(false);
                }
            });
            match done {
                Some(true) => {
                    self.ideate.rename = None;
                    run(self, ConceptOp::Rename { new_name: text });
                }
                Some(false) => self.ideate.rename = None,
                None => self.ideate.rename = Some((target, text)),
            }
            return;
        }
        if self.ideate.delete_concept.as_ref() == Some(&c) {
            let preview = crate::concept_ops::plan(root, index, &path, kind, &ConceptOp::Delete);
            let mut answer = None;
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Delete {name}?"));
                match &preview {
                    Ok(p) => {
                        ui.label(theme::supporting(p.summary()));
                    }
                    Err(e) => {
                        ui.colored_label(ui.visuals().warn_fg_color, e.to_string());
                    }
                }
                if ui.add_enabled(preview.is_ok(), theme::button("Delete")).clicked() {
                    answer = Some(true);
                }
                if ui.add(theme::button("Cancel")).clicked() {
                    answer = Some(false);
                }
            });
            match answer {
                Some(true) => {
                    self.ideate.delete_concept = None;
                    run(self, ConceptOp::Delete);
                }
                Some(false) => self.ideate.delete_concept = None,
                None => {}
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.add(theme::button("Rename\u{2026}")).clicked() {
                self.ideate.rename = Some((c.clone(), name.clone()));
            }
            if ui.add(theme::button("Delete\u{2026}")).clicked() {
                self.ideate.delete_concept = Some(c.clone());
            }
            let word = match kind {
                EntityKind::Topic => "Topic",
                EntityKind::Project => "Project",
                EntityKind::Paper => "Paper",
                EntityKind::Equation => "Equation",
            };
            ui.add(egui::Label::new(format!("{word}: {name} ({path})")).wrap());
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::concept_ops::ConceptOp;
    use crate::entity::EntityFiles as _;
    use crate::entity::{Access, EntityConfig};
    use crate::ingest::{self, IngestChoice};
    use crate::root::RootConfig;

    /// A library with one ingested paper, filed under topic `htgrs`.
    fn library() -> (tempfile::TempDir, KovanRoot, String) {
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        EntityConfig::topic("htgrs", "HTGRs").save(&root.topics_dir().join("htgrs")).unwrap();
        let pdf_path = dir.path().join("incoming.pdf");
        {
            use lopdf::{dictionary, Document, Object};
            let mut doc = Document::with_version("1.5");
            let pages_id = doc.new_object_id();
            let page_id = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id });
            let pages = dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page_id)], "Count" => 1 };
            doc.objects.insert(pages_id, Object::Dictionary(pages));
            let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
            doc.trailer.set("Root", catalog_id);
            let info_id = doc.add_object(dictionary! { "Title" => Object::string_literal("Loop Paper") });
            doc.trailer.set("Info", info_id);
            doc.save(&pdf_path).unwrap();
        }
        let preview = ingest::preview(&root, &pdf_path).unwrap();
        let citekey = preview.suggested_citekey.clone();
        let choice = IngestChoice { citekey: citekey.clone(), access: Access::Open, topics: vec!["htgrs".into()], projects: vec![], target: None };
        ingest::ingest(&root, &preview, choice).unwrap();
        (dir, root, citekey)
    }

    /// Methodology: in a library with one paper filed under `htgrs`, do
    /// what the Ideate hub's buttons do, in order: create a concept,
    /// connect the paper to it (Supports), list the paper's concepts,
    /// rename the concept, then delete it, with the paper's session open
    /// throughout. Pass: the concept exists; the connection is written
    /// through the one writer; the open session stays equal to the paper's
    /// file (#777);
    /// the hub lists `htgrs` (filed) then the new concept (connected),
    /// once each; the rename moves the connection to the new path; the
    /// delete removes the concept and its connection and leaves `htgrs`
    /// (~~its connection kept~~ CHANGED 2026-12-18, gh:#2146: deleted).
    /// Result 2026-12-18: passes.
    #[test]
    fn ideate_connects_creates_renames_and_deletes() {
        let (_dir, root, citekey) = library();
        let mut session = PaperSession::open(&root, &citekey).unwrap();
        let index = KnowledgeIndex::rebuild(&root);
        let (node, label) = create_concept(&root, &index, "Flow reversal").unwrap();
        let index = KnowledgeIndex::rebuild(&root);
        let paper = crate::graph::paper_node(&citekey);

        let msg = connect(&root, Some(&mut session), &paper, &(node.clone(), label.clone()), RelationKind::Supports).unwrap();
        assert!(msg.contains("Flow reversal"), "{msg}");
        let conns = relation::connections(&root, &index, &paper);
        assert!(conns.iter().any(|r| r.target == node && r.kind == RelationKind::Supports), "{conns:?}");
        let concepts = paper_concepts(&index, &citekey, &conns);
        let names: Vec<&str> = concepts.iter().map(|c| c.0.as_str()).collect();
        assert_eq!(names, vec!["htgrs", "flow-reversal"]);

        concept_op(&root, &index, Some(&mut session), "flow-reversal", EntityKind::Topic, &ConceptOp::Rename { new_name: "Loop flow reversal".into() }).unwrap();
        let index = KnowledgeIndex::rebuild(&root);
        let conns = relation::connections(&root, &index, &paper);
        assert!(conns.iter().any(|r| r.target == "collection:loop-flow-reversal"), "{conns:?}");
        // The paper's notes hold only the connection's id; the open session
        // still matches the file, so its next save overwrites nothing.
        let on_disk = std::fs::read_to_string(session.markdown_path()).unwrap();
        assert_eq!(session.markdown(), on_disk, "the open session stays in step");

        let err = concept_op(&root, &index, Some(&mut session), "no-such", EntityKind::Topic, &ConceptOp::Delete).unwrap_err();
        assert!(err.starts_with("could not do that"), "{err}");
        concept_op(&root, &index, Some(&mut session), "loop-flow-reversal", EntityKind::Topic, &ConceptOp::Delete).unwrap();
        let index = KnowledgeIndex::rebuild(&root);
        // gh:#2146: a concept's connections go with it.
        assert!(!root.topics_dir().join("loop-flow-reversal").exists());
        let left = relation::connections(&root, &index, &paper);
        assert!(left.is_empty(), "{left:?}");
        let on_disk = std::fs::read_to_string(session.markdown_path()).unwrap();
        assert_eq!(session.markdown(), on_disk, "the open session stays in step");
        let concepts = paper_concepts(&index, &citekey, &[]);
        assert_eq!(concepts.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), vec!["htgrs"]);
    }

    /// Methodology: draw the reader's Ideate window headless (BUGIS fonts,
    /// Gruvbox dark) at 1100 pt and 400 pt wide, with no paper (the advice
    /// to ingest), and with the paper of [`library`] connected to a concept
    /// with a long name, the finder holding a query, and a concept's Rename
    /// and Delete open. `KOVAN_SHOT_DIR` keeps the pictures. Pass: the
    /// toggle opens it; each frame draws; the window stays inside the
    /// screen at both widths (rows wrap). Result 2026-12-18: passes.
    #[test]
    fn the_ideate_window_draws_and_fits() {
        let (_dir, root, citekey) = library();
        let long = "A concept whose name is a long sentence about natural circulation in loops";
        let index = KnowledgeIndex::rebuild(&root);
        let (node, label) = create_concept(&root, &index, long).unwrap();
        let mut session = PaperSession::open(&root, &citekey).unwrap();
        connect(&root, Some(&mut session), &crate::graph::paper_node(&citekey), &(node, label), RelationKind::Contradicts).unwrap();
        let index = KnowledgeIndex::rebuild(&root);
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        bugis::Theme::GruvboxDark.apply(&ctx);
        let bg = ctx.global_style().visuals.panel_fill;
        let mut shots = crate::app::headless_shot::Shooter::default();
        let out_dir = std::env::var_os("KOVAN_SHOT_DIR").map(std::path::PathBuf::from);
        for (name, width) in [("desktop", 1100.0_f32), ("phone", 400.0)] {
            let mut r = PdfReaderState::new();
            assert!(!r.ideate_open());
            r.toggle_ideate();
            assert!(r.ideate_open());
            let size = egui::vec2(width, 900.0);
            let _ = shots.frame(&ctx, size, |ui| r.ideate_ui(ui.ctx(), None, None));
            r.ideate.query = "natural".into();
            r.ideate.new_concept = "Loop instability".into();
            let paper = crate::graph::paper_node(&citekey);
            let concepts = paper_concepts(&index, &citekey, &relation::connections(&root, &index, &paper));
            r.ideate.rename = Some((concepts[1].clone(), "Loop flow".into()));
            r.ideate.delete_concept = Some(concepts[0].clone());
            let mut out = None;
            for _ in 0..3 {
                out = Some(shots.frame(&ctx, size, |ui| r.ideate_ui(ui.ctx(), Some((&root, &index)), Some(&mut session))));
            }
            let rect = ctx
                .memory(|m| m.areas().visible_layer_ids().into_iter().filter(|l| l.order == egui::Order::Middle).find_map(|l| m.area_rect(l.id)))
                .expect("the window was drawn");
            if let (Some(d), Some(out)) = (&out_dir, out) {
                shots.save(&ctx, out, size, bg, &d.join(format!("ideate-{name}.png")));
            }
            // +1 pt, as `the_annotation_form_fits_and_pictures` allows: with
            // the real fonts the window's frame rounds to 400.1 pt at 400 pt
            // while its content wraps inside (checked in the picture).
            assert!(rect.left() >= 0.0 && rect.right() <= width + 1.0, "Ideate spans {rect:?} in a {width} pt screen");
            assert!(rect.height() > 420.0, "taller than a picker: {rect:?}");
            assert!(r.ideate_open());
        }
    }
}
