//! The "New…" form of the Codegen tab (gh:#2189): a function, struct or enum
//! described in boxes, written into one of the crate's files.
//!
//! The researcher's goal is to start something new without typing its
//! boilerplate. They need: the kind, a name, where it goes, and its inputs,
//! fields or variants. Next natural action: see it on the canvas. The form
//! writes nothing itself; the view plans the change.

use bugis::egui;
use bugis::style::type_scale;
use kovan_codegen::project::new_item::NewItem;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Kind {
    #[default]
    Function,
    Struct,
    Enum,
}

/// The form's contents.
#[derive(Default)]
pub struct NewPanel {
    pub open: bool,
    kind: Kind,
    name: String,
    file: Option<String>,
    /// One input, field or variant per line.
    lines: String,
    ret: String,
    /// Why the last Create was refused.
    pub refused: Option<String>,
}

/// `name: Type` per line; a line with no `:` keeps an empty type, which the
/// planner refuses by name.
fn pairs(lines: &str) -> Vec<(String, String)> {
    lines
        .lines()
        .map(|l| l.trim().trim_end_matches(','))
        .filter(|l| !l.is_empty())
        .map(|l| match l.split_once(':') {
            Some((n, t)) => (n.trim().to_string(), t.trim().to_string()),
            None => (l.to_string(), String::new()),
        })
        .collect()
}

impl NewPanel {
    /// Forget what was typed, after it has been created.
    pub fn clear(&mut self) {
        *self = NewPanel::default();
    }

    fn item(&self) -> NewItem {
        let name = self.name.trim().to_string();
        match self.kind {
            Kind::Function => NewItem::Function { name, params: pairs(&self.lines), ret: self.ret.trim().to_string() },
            Kind::Struct => NewItem::Struct { name, fields: pairs(&self.lines) },
            Kind::Enum => NewItem::Enum { name, variants: self.lines.lines().map(|l| l.trim().trim_end_matches(',').to_string()).filter(|l| !l.is_empty()).collect() },
        }
    }

    /// Draw the form; `files` are the crate's sources and `current` the open
    /// one. Returns the file and item on Create.
    pub fn ui(&mut self, ui: &mut egui::Ui, files: &[String], current: Option<&str>) -> Option<(String, NewItem)> {
        ui.label(egui::RichText::new("New item").size(type_scale::SECTION_HEADING));
        ui.horizontal_wrapped(|ui| {
            for (kind, label) in [(Kind::Function, "Function"), (Kind::Struct, "Struct"), (Kind::Enum, "Enum")] {
                ui.radio_value(&mut self.kind, kind, label);
            }
        });
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(&mut self.name).id_salt("codegen_new_name").hint_text("new_name").desired_width(360.0));
        let fallback = current.map(str::to_string).or_else(|| files.iter().find(|f| *f == "src/lib.rs").or_else(|| files.first()).cloned());
        let file = self.file.clone().filter(|f| files.contains(f)).or(fallback);
        ui.label("In file");
        egui::ComboBox::from_id_salt("codegen_new_file").selected_text(file.as_deref().unwrap_or("")).show_ui(ui, |ui| {
            for f in files {
                if ui.selectable_label(file.as_ref() == Some(f), f).clicked() {
                    self.file = Some(f.clone());
                }
            }
        });
        let (label, hint) = match self.kind {
            Kind::Function => ("Inputs, one per line", "mass: f64"),
            Kind::Struct => ("Fields, one per line", "volume: f64"),
            Kind::Enum => ("Variants, one per line", "Cylinder(f64)"),
        };
        ui.label(label);
        ui.add(egui::TextEdit::multiline(&mut self.lines).id_salt("codegen_new_lines").hint_text(hint).desired_rows(4).desired_width(360.0).code_editor());
        if self.kind == Kind::Function {
            ui.label("Returns (empty for nothing)");
            ui.add(egui::TextEdit::singleline(&mut self.ret).id_salt("codegen_new_ret").hint_text("f64").desired_width(360.0));
            ui.weak("A todo!() unit test is written with it. It fails until you write it.");
        }
        if let Some(why) = &self.refused {
            ui.colored_label(ui.visuals().error_fg_color, why);
        }
        let ready = !self.name.trim().is_empty() && file.is_some();
        let create = ui.add_enabled(ready, egui::Button::new(egui::RichText::new("Create").size(type_scale::BODY)).min_size(egui::vec2(96.0, type_scale::BUTTON_HEIGHT)));
        match (create.clicked(), file) {
            (true, Some(file)) => Some((file, self.item())),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_lines_become_the_item() {
        let mut form = NewPanel { name: " decay ".to_string(), lines: "n: f64,\n\n  t : Vec<(u8, u8)>\nbad\n".to_string(), ret: "f64".to_string(), ..NewPanel::default() };
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(form.item(), NewItem::Function { name: "decay".to_string(), params: vec![pair("n", "f64"), pair("t", "Vec<(u8, u8)>"), pair("bad", "")], ret: "f64".to_string() });
        form.kind = Kind::Enum;
        form.lines = "A,\nB { x: u8 }".to_string();
        assert_eq!(form.item(), NewItem::Enum { name: "decay".to_string(), variants: vec!["A".to_string(), "B { x: u8 }".to_string()] });
    }
}
