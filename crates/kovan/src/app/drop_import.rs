// SPDX-License-Identifier: AGPL-3.0-only
//! Drag and drop PDFs into the window to import them (GitHub #2092).
//!
//! Nothing here imports anything itself. A dropped PDF is queued, and the
//! app opens each one in turn through `DigitiseApp::open_document`, the
//! same path "Open PDF…" takes. That path shows the PDF in the reader at
//! once and then offers the ingest (the "Ingest this PDF?" prompt, or the
//! ingest form directly when "Always ingest opened PDFs automatically" is
//! on). So reading never waits on filing, and there is no second importer.
//! The next queued PDF opens once the previous one's prompt or ingest form
//! is closed.
//!
//! With no library open, the drops stay queued and Home asks for a library
//! first; they open as soon as one is.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use eframe::egui;

/// What a drop held.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct DropReport {
    /// PDFs queued for import.
    pub(super) queued: usize,
    /// Files that are not PDFs, which are not imported.
    pub(super) skipped: Vec<String>,
}

/// The dropped PDFs still to open, oldest first.
#[derive(Debug, Default)]
pub(super) struct DropQueue {
    pending: VecDeque<PathBuf>,
}

/// Whether `path` names a PDF, by its extension (any case).
pub(super) fn is_pdf(path: &Path) -> bool {
    match path.extension() {
        Some(ext) => ext.eq_ignore_ascii_case("pdf"),
        None => false,
    }
}

impl DropQueue {
    /// Queue the PDFs among `files`, each once, and report what was left
    /// out.
    pub(super) fn accept(&mut self, files: &[PathBuf]) -> DropReport {
        let mut report = DropReport::default();
        for path in files {
            if is_pdf(path) {
                if !self.pending.contains(path) {
                    self.pending.push_back(path.clone());
                }
                report.queued += 1;
            } else {
                report.skipped.push(path.display().to_string());
            }
        }
        report
    }

    /// How many dropped PDFs are still waiting.
    pub(super) fn len(&self) -> usize {
        self.pending.len()
    }

    /// The next PDF to open, unless the app is `busy` with the previous
    /// one's prompt or ingest form.
    pub(super) fn next_ready(&mut self, busy: bool) -> Option<PathBuf> {
        match busy {
            true => None,
            false => self.pending.pop_front(),
        }
    }
}

/// The one-line status a drop leaves, or `None` when there is nothing to
/// say. `has_library` is whether a Kovan folder is open.
pub(super) fn describe(report: &DropReport, has_library: bool, waiting: usize) -> Option<String> {
    let mut parts = Vec::new();
    if report.queued > 0 && !has_library {
        parts.push(format!(
            "Open or create a Kovan folder to import the {waiting} dropped PDF(s)."
        ));
    } else if waiting > 1 {
        parts.push(format!(
            "{waiting} dropped PDFs to import; each opens after the previous one is filed or skipped."
        ));
    }
    if !report.skipped.is_empty() {
        parts.push(format!("Not a PDF, not imported: {}.", report.skipped.join(", ")));
    }
    match parts.is_empty() {
        true => None,
        false => Some(parts.join(" ")),
    }
}

/// The paths of the files dropped on the window this frame. egui hands
/// each over as a handle; only its path is kept (desktop kovan reads the
/// file from disk). GUI input: the queue it feeds is tested directly.
pub(super) fn dropped_paths(ctx: &egui::Context) -> Vec<PathBuf> {
    ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect())
}

/// While files are dragged over the window, draw a drop target over it.
/// GUI drawing: what a drop does is tested through [`DropQueue`] and the
/// app's `accept_dropped`.
pub(super) fn hover_overlay(ctx: &egui::Context, has_library: bool) {
    let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
    if !hovering {
        return;
    }
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("kovan_drop_target"),
    ));
    painter.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(170));
    let text = match has_library {
        true => "Drop PDFs to import them into this Kovan folder",
        false => "Drop PDFs here; you will be asked to open a Kovan folder first",
    };
    painter.text(
        screen.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(super::theme::type_scale::PAGE_HEADING),
        egui::Color32::WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dropped(path: &str) -> PathBuf {
        PathBuf::from(path)
    }

    #[test]
    fn pdfs_queue_in_order_once_and_other_files_are_reported() {
        let mut q = DropQueue::default();
        let report = q.accept(&[dropped("/a.pdf"), dropped("/notes.txt"), dropped("/B.PDF"), dropped("/x")]);
        assert_eq!(report.queued, 2);
        assert_eq!(report.skipped, vec!["/notes.txt".to_string(), "/x".to_string()]);
        q.accept(&[dropped("/a.pdf")]);
        assert_eq!(q.len(), 2, "a PDF dropped twice is queued once");
        assert_eq!(q.next_ready(true), None, "busy: wait");
        assert_eq!(q.next_ready(false), Some(PathBuf::from("/a.pdf")));
        assert_eq!(q.next_ready(false), Some(PathBuf::from("/B.PDF")));
        assert_eq!(q.next_ready(false), None);
    }

    #[test]
    fn the_status_line_asks_for_a_library_and_names_skipped_files() {
        let one = DropReport { queued: 1, skipped: Vec::new() };
        assert_eq!(describe(&one, true, 1), None);
        assert!(describe(&one, false, 1).unwrap().contains("Open or create a Kovan folder"));
        assert!(describe(&one, true, 3).unwrap().contains("3 dropped PDFs"));
        let txt = DropReport { queued: 0, skipped: vec!["/n.txt".into()] };
        assert!(describe(&txt, true, 0).unwrap().contains("/n.txt"));
    }
}
