//! The Codegen canvas: one function drawn as typed ports and blocks
//! (gh:#2179 slice 1). Read-only for now; edits go through the shared
//! session in slice 3.
//!
//! The model is `kovan_codegen::project::canvas_model` (pure, tested
//! there); this module only draws it, with BUGIS's ink and type scale.
//! Unsupported constructs are drawn greyed with their reason on hover, never
//! hidden (ADR 02). Inputs sit on the left, the output on the right; blocks
//! flow left to right and wrap into stages. The canvas scrolls both ways so
//! nothing clips at a small window size.

use bugis::egui;
use bugis::style::type_scale;
use bugis::Ink;
use kovan_codegen::project::canvas_model::FunctionGraph;
use kovan_codegen::project::drag_drop::Support;

const BLOCK_W: f32 = 200.0;
const BLOCK_H: f32 = 56.0;
const GAP_X: f32 = 48.0;
const GAP_Y: f32 = 40.0;
const PORT_W: f32 = 180.0;
const MARGIN: f32 = 16.0;

/// What one frame drew, for tests and the status line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CanvasDrawn {
    pub blocks: usize,
    pub greyed: usize,
    pub ports: usize,
}

fn port_box(ui: &mut egui::Ui, ink: &Ink, rect: egui::Rect, name: &str, ty: &str) {
    let p = ui.painter();
    p.rect_filled(rect, 6.0, ink.card);
    p.rect_stroke(rect, 6.0, egui::Stroke::new(1.5, ink.border), egui::StrokeKind::Inside);
    p.text(rect.left_top() + egui::vec2(8.0, 6.0), egui::Align2::LEFT_TOP, name, egui::FontId::proportional(type_scale::BODY), ink.text);
    p.text(rect.left_bottom() + egui::vec2(8.0, -6.0), egui::Align2::LEFT_BOTTOM, ty, egui::FontId::monospace(type_scale::METADATA), ink.muted);
}

/// Draw `graph` filling `ui`.
pub fn canvas_ui(ui: &mut egui::Ui, graph: &FunctionGraph) -> CanvasDrawn {
    let ink = Ink::of_ui(ui);
    let mut drawn = CanvasDrawn::default();
    let cols = graph.blocks.iter().map(|b| b.cell.0 + 1).max().unwrap_or(0) as f32;
    let rows = graph.blocks.iter().map(|b| b.cell.1 + 1).max().unwrap_or(1) as f32;
    let n_ports = graph.inputs.len().max(1) as f32;
    let body_x = MARGIN + PORT_W + GAP_X;
    let width = body_x + cols * (BLOCK_W + GAP_X) + PORT_W + MARGIN;
    let height = MARGIN * 2.0 + (rows * (BLOCK_H + GAP_Y)).max(n_ports * (BLOCK_H + 12.0));
    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        let (area, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
        let origin = area.left_top();
        for (i, port) in graph.inputs.iter().enumerate() {
            let r = egui::Rect::from_min_size(origin + egui::vec2(MARGIN, MARGIN + i as f32 * (BLOCK_H + 12.0)), egui::vec2(PORT_W, BLOCK_H));
            port_box(ui, &ink, r, &port.name, &port.ty);
            drawn.ports += 1;
        }
        let block_rect = |cell: (usize, usize)| {
            egui::Rect::from_min_size(origin + egui::vec2(body_x + cell.0 as f32 * (BLOCK_W + GAP_X), MARGIN + cell.1 as f32 * (BLOCK_H + GAP_Y)), egui::vec2(BLOCK_W, BLOCK_H))
        };
        // Statement order, faint: layout is not program semantics.
        for pair in graph.blocks.windows(2) {
            let (a, b) = (block_rect(pair[0].cell), block_rect(pair[1].cell));
            ui.painter().line_segment([a.right_center(), b.left_center()], egui::Stroke::new(1.0, ink.grid));
        }
        for block in &graph.blocks {
            let r = block_rect(block.cell);
            let (fill, text, reason) = match &block.support {
                Support::Graphical => (ink.card, ink.text, None),
                Support::Unsupported { reason } => (ink.bg, ink.muted, Some(reason.as_str())),
            };
            let p = ui.painter();
            p.rect_filled(r, 6.0, fill);
            p.rect_stroke(r, 6.0, egui::Stroke::new(1.5, ink.border), egui::StrokeKind::Inside);
            p.text(r.left_top() + egui::vec2(8.0, 6.0), egui::Align2::LEFT_TOP, format!("{:?}", block.construct).split('(').next().unwrap_or(""), egui::FontId::proportional(type_scale::SUPPORTING), text);
            p.text(r.left_bottom() + egui::vec2(8.0, -6.0), egui::Align2::LEFT_BOTTOM, &block.label, egui::FontId::monospace(type_scale::METADATA), text);
            let response = ui.interact(r, ui.id().with(("codegen_block", block.cell)), egui::Sense::hover());
            match reason {
                Some(reason) => {
                    // Not a colour-only cue: the hover names the reason.
                    let _ = response.on_hover_text(format!("Not editable graphically: {reason}. Edit it in Kvim."));
                    drawn.greyed += 1;
                }
                None => {
                    let _ = response.on_hover_text(&block.label);
                }
            }
            drawn.blocks += 1;
        }
        if let Some(out) = &graph.output {
            let x = body_x + cols * (BLOCK_W + GAP_X);
            let r = egui::Rect::from_min_size(origin + egui::vec2(x, MARGIN), egui::vec2(PORT_W, BLOCK_H));
            port_box(ui, &ink, r, &out.name, &out.ty);
            drawn.ports += 1;
        }
    });
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;
    use kovan_codegen::project::canvas_model::function_graph;

    #[test]
    fn canvas_draws_every_block_headless() {
        let text = "fn f(q: f64, a: f64) -> f64 { let y = g(q); let z = h()?; y * a }";
        let graph = match function_graph(text, "f") {
            Ok(g) => g,
            Err(e) => panic!("no graph: {e:?}"),
        };
        let ctx = egui::Context::default();
        let mut drawn = CanvasDrawn::default();
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0))), ..Default::default() };
        let _ = ctx.run_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                drawn = canvas_ui(ui, &graph);
            });
        });
        assert_eq!(drawn, CanvasDrawn { blocks: 3, greyed: 1, ports: 3 });
    }
}
