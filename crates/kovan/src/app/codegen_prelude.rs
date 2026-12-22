//! The Prelude view of the Codegen tab (gh:#2180): choose which items are the
//! crate's public API, and where in the prelude each sits.
//!
//! The researcher's goal is to publish a function or type without editing
//! `use` lines. They need: the items, which are public now, and any other
//! name they are already exported as. Next natural action: apply, then save.
//! Nothing changes until Apply.

use bugis::egui;
use bugis::style::type_scale;
use kovan_codegen::project::discovery::{discover_symbols, resolve_reexports, Discovered};
use kovan_codegen::project::indices::SymbolKind;
use kovan_codegen::project::prelude_view::{current, Choice, Place};

use super::codegen_view::module_of;

/// One item that can be placed.
#[derive(Debug, Clone)]
pub struct Row {
    pub choice: Choice,
    pub kind: &'static str,
    /// `None` while it is not in the prelude.
    pub place: Option<Place>,
    /// Other public paths to it.
    pub also: Vec<String>,
}

#[derive(Default)]
pub struct PreludePanel {
    pub open: bool,
    rows: Option<Vec<Row>>,
    pub refused: Option<String>,
}

/// The items of the crate's `files`, placed as its prelude has them.
pub fn rows(files: &[(String, String)]) -> Vec<Row> {
    let parsed: Vec<(String, String, Discovered)> = files
        .iter()
        .filter(|(path, _)| !path.starts_with("src/prelude"))
        .filter_map(|(path, text)| {
            let module = module_of(path)?;
            let found = discover_symbols(&module, text).ok()?;
            Some((path.clone(), module, found))
        })
        .collect();
    let all: Vec<Discovered> = parsed.iter().map(|p| p.2.clone()).collect();
    let exported = resolve_reexports(&all);
    let placed = current(files);
    let mut out = Vec::new();
    for (file, file_module, found) in &parsed {
        for s in &found.symbols {
            let kind = match s.kind {
                SymbolKind::FreeFunction => "function",
                SymbolKind::Struct => "struct",
                SymbolKind::Enum => "enum",
                SymbolKind::Alias => "type",
                SymbolKind::Method { .. } => continue,
            };
            let path = format!("{}::{}", s.module, s.name);
            let place = placed.iter().find(|(p, _)| *p == path).map(|p| p.1);
            let also = exported.iter().filter(|e| e.item.as_deref() == Some(path.as_str()) && !e.path.starts_with("crate::prelude")).map(|e| e.path.clone()).collect();
            let choice = Choice { module: s.module.clone(), name: s.name.clone(), file: file.clone(), file_module: file_module.clone(), place: place.unwrap_or(Place::Root) };
            out.push(Row { choice, kind, place, also });
        }
    }
    out.sort_by(|a, b| (&a.choice.module, &a.choice.name).cmp(&(&b.choice.module, &b.choice.name)));
    out
}

fn label(place: Option<Place>) -> &'static str {
    match place {
        None => "private",
        Some(Place::Root) => "prelude",
        Some(Place::Physics) => "prelude::physics",
        Some(Place::Numerics) => "prelude::numerics",
    }
}

impl PreludePanel {
    /// Read the crate again next time, dropping unapplied choices.
    pub fn invalidate(&mut self) {
        self.rows = None;
    }

    /// Draw the list; returns the whole selection on Apply.
    pub fn ui(&mut self, ui: &mut egui::Ui, files: &[(String, String)]) -> Option<Vec<Choice>> {
        let list = self.rows.get_or_insert_with(|| rows(files));
        ui.label(egui::RichText::new("Public prelude").size(type_scale::SECTION_HEADING));
        ui.weak("What is listed here is the crate's public API. Placing an item makes it `pub`.");
        if let Some(why) = &self.refused {
            ui.colored_label(ui.visuals().error_fg_color, why);
        }
        let mut apply = false;
        if ui.add(egui::Button::new(egui::RichText::new("Apply").size(type_scale::BODY)).min_size(egui::vec2(96.0, type_scale::BUTTON_HEIGHT))).clicked() {
            apply = true;
        }
        ui.separator();
        egui::ScrollArea::vertical().id_salt("codegen_prelude").auto_shrink([false, false]).show(ui, |ui| {
            for (i, row) in list.iter_mut().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt(("codegen_prelude_place", i)).width(150.0).selected_text(label(row.place)).show_ui(ui, |ui| {
                        for place in [None, Some(Place::Root), Some(Place::Physics), Some(Place::Numerics)] {
                            ui.selectable_value(&mut row.place, place, label(place));
                        }
                    });
                    ui.label(egui::RichText::new(format!("{}::{}", row.choice.module, row.choice.name)).monospace());
                    ui.weak(row.kind);
                    if !row.also.is_empty() {
                        ui.weak(format!("also exported as {}", row.also.join(", ")));
                    }
                });
            }
            if list.is_empty() {
                ui.weak("This crate has no functions or types yet.");
            }
        });
        apply.then(|| list.iter().filter_map(|r| r.place.map(|place| Choice { place, ..r.choice.clone() })).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_show_what_the_prelude_has_now() {
        let files: Vec<(String, String)> = [
            ("src/lib.rs", "pub mod a;\npub use a::decay as top;\npub mod prelude;\n"),
            ("src/a.rs", "pub fn decay() {}\npub(crate) struct Cell;\nimpl Cell { fn v(&self) {} }\n"),
            ("src/prelude.rs", "// Generated: public prelude. Re-exports only.\npub use crate::a::decay;\n"),
        ]
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
        let found = rows(&files);
        let shown: Vec<(String, Option<Place>, Vec<String>)> = found.iter().map(|r| (r.choice.name.clone(), r.place, r.also.clone())).collect();
        assert_eq!(shown, [("Cell".to_string(), None, Vec::new()), ("decay".to_string(), Some(Place::Root), vec!["crate::top".to_string()])]);
    }
}
