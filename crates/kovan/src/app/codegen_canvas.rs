//! The Codegen canvas: one function as a data-flow diagram, with wires for
//! its variables, pan, zoom and fit, and click-to-select (gh:#2179).
//!
//! The model and its layout are `kovan_codegen::project::canvas_flow` (pure,
//! tested there); this module only draws them, with BUGIS's ink and type
//! scale. Unsupported constructs are greyed with their reason on hover, never
//! hidden (ADR 02). Drag the background or scroll to pan; Ctrl + scroll or
//! pinch to zoom. The layout follows Xcos's left-to-right diagrams (idea
//! only; no Scilab code is used).

use bugis::egui::{self, Align2, Color32, FontId, Pos2, Rect, Stroke, Vec2};
use bugis::style::type_scale;
use bugis::Ink;
use kovan_codegen::project::canvas_flow::{Flow, NodeKind};
use kovan_codegen::project::drag_drop::Support;

pub const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 2.0;
const GRID: f32 = 20.0;
const MARGIN: f32 = 32.0;
/// The first view of a function is never shrunk below this: text stays
/// readable and the rest is a pan away. The Fit button shows everything.
pub const READABLE_ZOOM: f32 = 0.75;

/// Pan and zoom. `pan` is where the diagram's origin sits, from the canvas's
/// top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub pan: Vec2,
    pub zoom: f32,
    /// On the next frame, fit the diagram, shrinking no further than this.
    pub fit: Option<f32>,
}

impl Default for Camera {
    fn default() -> Self {
        Self { pan: Vec2::splat(MARGIN), zoom: 1.0, fit: Some(READABLE_ZOOM) }
    }
}

impl Camera {
    /// Zoom by `factor`, keeping the point `about` (from the canvas's top
    /// left) where it is.
    pub fn zoom_about(&mut self, about: Vec2, factor: f32) {
        let zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let k = zoom / self.zoom;
        self.pan = about - (about - self.pan) * k;
        self.zoom = zoom;
    }

    /// Show all of `flow` in a canvas of `size`, no larger than full size.
    fn fit_to(&mut self, flow: &Flow, size: Vec2, floor: f32) {
        let (min, max) = flow.bounds();
        let span = egui::vec2(max.0 - min.0, max.1 - min.1);
        let room = size - Vec2::splat(2.0 * MARGIN);
        self.zoom = (room.x / span.x).min(room.y / span.y).clamp(floor, 1.0);
        // Centred; a diagram too big for the canvas starts at its inputs.
        let spare = (size - span * self.zoom) * 0.5;
        self.pan = egui::vec2(spare.x.max(MARGIN), spare.y.max(MARGIN)) - egui::vec2(min.0, min.1) * self.zoom;
        self.fit = None;
    }
}

/// What one frame drew and what was clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CanvasDrawn {
    pub blocks: usize,
    pub greyed: usize,
    pub wires: usize,
    /// A node the user clicked.
    pub clicked: Option<usize>,
    /// A node the user double-clicked.
    pub opened: Option<usize>,
}

/// Draw `flow` filling `ui`, with `selected` outlined.
pub fn canvas_ui(ui: &mut egui::Ui, flow: &Flow, camera: &mut Camera, selected: Option<usize>) -> CanvasDrawn {
    let ink = Ink::of_ui(ui);
    let wire_colour = ink.ok;
    let chosen = ui.visuals().selection.bg_fill;
    let mut drawn = CanvasDrawn::default();
    let (area, background) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
    if let Some(floor) = camera.fit {
        camera.fit_to(flow, area.size(), floor);
    }
    if background.dragged() {
        camera.pan += background.drag_delta();
    }
    if let Some(at) = ui.input(|i| i.pointer.hover_pos()).filter(|p| area.contains(*p)) {
        let (zoom, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
        if zoom != 1.0 {
            camera.zoom_about(at - area.min, zoom);
        }
        camera.pan += scroll;
    }
    let (pan, z) = (camera.pan, camera.zoom);
    let at = |x: f32, y: f32| area.min + pan + egui::vec2(x, y) * z;
    let painter = ui.painter_at(area);

    // Dotted grid, thinned out when zoomed far out.
    let step = if z < 0.6 { GRID * 2.0 * z } else { GRID * z };
    let mut x = area.min.x + pan.x.rem_euclid(step);
    while x < area.max.x {
        let mut y = area.min.y + pan.y.rem_euclid(step);
        while y < area.max.y {
            painter.circle_filled(Pos2::new(x, y), 1.0, ink.grid);
            y += step;
        }
        x += step;
    }

    for edge in &flow.edges {
        let points: Vec<Pos2> = flow.route(edge).iter().map(|p| at(p.0, p.1)).collect();
        let lit = selected == Some(edge.from) || selected == Some(edge.to);
        let colour = if edge.control { ui.visuals().warn_fg_color } else { wire_colour };
        let width = if lit { 3.0 } else { 1.5 };
        for pair in points.windows(2) {
            painter.line_segment([pair[0], pair[1]], Stroke::new(width, colour));
        }
        if edge.control {
            if let Some(p) = points.first() {
                painter.text(*p + egui::vec2(6.0, 4.0), Align2::LEFT_TOP, &edge.label, FontId::monospace(type_scale::METADATA * z), colour);
            }
        }
        drawn.wires += 1;
    }

    for (i, node) in flow.nodes.iter().enumerate() {
        let r = Rect::from_min_size(at(node.x, node.y), egui::vec2(node.w, node.h) * z);
        let greyed = matches!(node.support, Support::Unsupported { .. });
        let port = node.kind != NodeKind::Block;
        let fill = if greyed { ink.bg } else { ink.card };
        let text = if greyed { ink.muted } else { ink.text };
        let border = if selected == Some(i) {
            Stroke::new(3.0, chosen)
        } else if port {
            Stroke::new(1.5, wire_colour)
        } else {
            Stroke::new(1.5, ink.border)
        };
        let round = if port { r.height() / 2.0 } else { 8.0 * z };
        painter.rect_filled(r, round, fill);
        painter.rect_stroke(r, round, border, egui::StrokeKind::Inside);
        // Text never spills out of its node.
        let inside = painter.with_clip_rect(r.shrink(3.0).intersect(area));
        let title_y = if port { r.height() * 0.34 } else { 20.0 * z };
        let under_y = if port { r.height() * 0.72 } else { 40.0 * z };
        inside.text(Pos2::new(r.center().x, r.min.y + title_y), Align2::CENTER_CENTER, &node.title, FontId::proportional(type_scale::BODY * z), text);
        inside.text(Pos2::new(r.center().x, r.min.y + under_y), Align2::CENTER_CENTER, &node.subtitle, FontId::monospace(type_scale::METADATA * z), ink.muted);
        if node.kind == NodeKind::Block {
            for (p, name) in node.inputs.iter().enumerate() {
                let (px, py) = flow.in_port(i, p);
                let tip = at(px, py);
                arrow(&painter, tip, z, wire_colour);
                inside.text(tip + egui::vec2(8.0 * z, 0.0), Align2::LEFT_CENTER, name, FontId::monospace(type_scale::METADATA * z), ink.muted);
            }
        } else if node.kind == NodeKind::Result {
            let (px, py) = flow.in_port(i, 0);
            arrow(&painter, at(px, py), z, wire_colour);
        }
        if flow.edges.iter().any(|e| e.from == i && !e.control) {
            let (px, py) = flow.out_port(i);
            painter.circle_filled(at(px, py), 4.0 * z, wire_colour);
        }
        let hit = r.intersect(area);
        if hit.is_positive() {
            let mut response = ui.interact(hit, ui.id().with(("codegen_node", i)), egui::Sense::click());
            if let Support::Unsupported { reason } = &node.support {
                response = response.on_hover_text(reason.as_str());
            }
            if response.clicked() {
                drawn.clicked = Some(i);
            }
            if response.double_clicked() {
                drawn.opened = Some(i);
            }
        }
        if node.kind == NodeKind::Block {
            drawn.blocks += 1;
            if greyed {
                drawn.greyed += 1;
            }
        }
    }
    drawn
}

/// An input arrowhead with its point on `tip`.
fn arrow(painter: &egui::Painter, tip: Pos2, z: f32, colour: Color32) {
    let back = tip - egui::vec2(9.0 * z, 0.0);
    painter.add(egui::Shape::convex_polygon(
        vec![tip, back + egui::vec2(0.0, 6.0 * z), back - egui::vec2(0.0, 6.0 * z)],
        colour,
        Stroke::NONE,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use kovan_codegen::project::canvas_flow::{crate_functions, flow};

    fn diagram() -> Flow {
        let src = "fn g(a: f64) -> f64 { a }\nfn f(x: f64) -> f64 { let y = g(x); println!(\"{}\", y); y * 2.0 }\n";
        match flow(src, "f", &crate_functions(&[("src/lib.rs".to_string(), src.to_string())])) {
            Ok(f) => f,
            Err(e) => panic!("{e:?}"),
        }
    }

    #[test]
    fn it_draws_every_block_and_wire_and_fits_a_small_canvas() {
        let flow = diagram();
        let ctx = egui::Context::default();
        let mut camera = Camera::default();
        let mut drawn = CanvasDrawn::default();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(500.0, 300.0))), ..Default::default() };
        let _ = ctx.run_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                drawn = canvas_ui(ui, &flow, &mut camera, Some(1));
            });
        });
        assert_eq!((drawn.blocks, drawn.greyed, drawn.wires), (3, 1, flow.edges.len()));
        assert_eq!(camera.zoom, READABLE_ZOOM, "the first view stays readable");
        assert_eq!(camera.fit, None);
        camera.fit = Some(MIN_ZOOM);
        camera.fit_to(&flow, egui::vec2(500.0, 300.0), MIN_ZOOM);
        assert!(camera.zoom < READABLE_ZOOM, "Fit shows it all: {}", camera.zoom);
    }

    #[test]
    fn zoom_keeps_the_point_under_the_pointer_and_is_bounded() {
        let mut camera = Camera { pan: egui::vec2(10.0, 20.0), zoom: 1.0, fit: None };
        let about = egui::vec2(100.0, 80.0);
        let before = (about - camera.pan) / camera.zoom;
        camera.zoom_about(about, 1.5);
        assert!(((about - camera.pan) / camera.zoom - before).length() < 1e-3);
        camera.zoom_about(about, 100.0);
        assert_eq!(camera.zoom, MAX_ZOOM);
        camera.zoom_about(about, 0.0);
        assert_eq!(camera.zoom, MIN_ZOOM);
    }
}
