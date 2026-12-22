//! The Codegen canvas: one function as a data-flow diagram, with wires for
//! its variables, pan, zoom and fit, and click-to-select (gh:#2179).
//!
//! The model and its layout are `kovan_codegen::project::canvas_flow` (pure,
//! tested there); this module only draws them, with BUGIS's ink and type
//! scale. Unsupported constructs are greyed with their reason on hover, never
//! hidden (ADR 02). `if`, `match` and loops are containers with a region per
//! arm. A wire is plain for immutable access, red and dashed for mutable
//! access, and dotted with "wrong type" when a signature no longer fits; the
//! dashes and words carry the meaning without colour. Drag the background or scroll to pan; Ctrl + scroll or
//! pinch to zoom. The layout follows Xcos's left-to-right diagrams (idea
//! only; no Scilab code is used).
//!
//! Right-clicking a block offers the changes that can be made to it, and the
//! methods of the value it defines. A block can be dragged: the view decides
//! whether that moves its code or only its place in the picture.

use bugis::egui::{self, Align2, Color32, FontId, Pos2, Rect, Stroke, Vec2};
use bugis::style::type_scale;
use bugis::Ink;
use kovan_codegen::project::canvas_flow::{Edge, Flow, NodeKind, ARM_HEAD, HEAD_H, PAD};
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

/// A change picked from a block's right-click menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItem {
    /// The index into [`Extras::blocks`].
    AddBefore(usize),
    AddAfter(usize),
    Edit,
    Duplicate,
    Earlier,
    Later,
    Delete,
    /// The index into the node's [`Extras::methods`].
    Method(usize),
}

/// What the view knows about the nodes that the diagram does not.
#[derive(Debug, Default)]
pub struct Extras {
    /// A word at a node's top right, such as a test result.
    pub tags: Vec<(usize, String, Color32)>,
    /// The blocks that can be added beside a statement.
    pub blocks: Vec<String>,
    /// The methods of the value each node defines; empty for most.
    pub methods: Vec<Vec<String>>,
}

/// The right-click menu of one node.
fn menu(ui: &mut egui::Ui, node: usize, statement: bool, extras: &Extras) -> Option<MenuItem> {
    let mut picked = None;
    let methods = extras.methods.get(node).map(Vec::as_slice).unwrap_or(&[]);
    let mut item = |ui: &mut egui::Ui, label: &str, what: MenuItem| {
        if ui.button(label).clicked() {
            picked = Some(what);
            ui.close();
        }
    };
    if !methods.is_empty() {
        ui.menu_button("Call a method", |ui| {
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for (k, label) in methods.iter().enumerate() {
                    item(ui, label, MenuItem::Method(k));
                }
            });
        });
    }
    if statement {
        item(ui, "Edit…", MenuItem::Edit);
        ui.menu_button("Add before", |ui| {
            for (k, label) in extras.blocks.iter().enumerate() {
                item(ui, label, MenuItem::AddBefore(k));
            }
        });
        ui.menu_button("Add after", |ui| {
            for (k, label) in extras.blocks.iter().enumerate() {
                item(ui, label, MenuItem::AddAfter(k));
            }
        });
        item(ui, "Duplicate", MenuItem::Duplicate);
        item(ui, "Move earlier", MenuItem::Earlier);
        item(ui, "Move later", MenuItem::Later);
        ui.separator();
        ui.menu_button("Delete", |ui| item(ui, "Delete this block (Undo brings it back)", MenuItem::Delete));
    }
    picked
}

/// What one frame drew and what was clicked.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CanvasDrawn {
    pub blocks: usize,
    pub greyed: usize,
    pub wires: usize,
    /// A node the user clicked.
    pub clicked: Option<usize>,
    /// A node the user double-clicked.
    pub opened: Option<usize>,
    /// Where the canvas is on screen.
    pub area: Option<Rect>,
    /// A wire dragged from a node's output onto `(node, input)`.
    pub wired: Option<(usize, usize, usize)>,
    /// A block being dragged, and how far it went this frame, in diagram
    /// units.
    pub dragged: Option<(usize, Vec2)>,
    /// A dragged block let go.
    pub dropped: Option<usize>,
    /// A change picked from a block's menu.
    pub menu: Option<(usize, MenuItem)>,
}

/// Draw `flow` filling `ui`, with `selected` outlined.
pub fn canvas_ui(ui: &mut egui::Ui, flow: &Flow, camera: &mut Camera, selected: Option<usize>, failing: &[usize], extras: &Extras) -> CanvasDrawn {
    let ink = Ink::of_ui(ui);
    let wire_colour = ink.text;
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
    drawn.area = Some(area);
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

    for (i, node) in flow.nodes.iter().enumerate() {
        let r = Rect::from_min_size(at(node.x, node.y), egui::vec2(node.w, node.h) * z);
        let greyed = matches!(node.support, Support::Unsupported { .. });
        let port = matches!(node.kind, NodeKind::Param | NodeKind::Result);
        let holder = node.kind == NodeKind::Container;
        let warned = !node.warnings.is_empty();
        let fill = if greyed || holder { ink.bg } else { ink.card };
        let text = if greyed { ink.muted } else { ink.text };
        let border = if failing.contains(&i) {
            Stroke::new(3.0, ink.error)
        } else if selected == Some(i) {
            Stroke::new(3.0, chosen)
        } else if warned {
            Stroke::new(2.0, ink.warn)
        } else if port {
            Stroke::new(1.5, wire_colour)
        } else {
            Stroke::new(1.5, ink.border)
        };
        let round = if port { r.height() / 2.0 } else { 8.0 * z };
        painter.rect_filled(r, round, fill);
        painter.rect_stroke(r, round, border, egui::StrokeKind::Inside);
        if holder {
            for (k, arm) in node.arms.iter().enumerate() {
                let top = r.min.y + arm.y * z;
                painter.line_segment([Pos2::new(r.min.x, top), Pos2::new(r.max.x, top)], Stroke::new(1.0, ink.border));
                let label = Pos2::new(r.min.x + PAD * z, top + ARM_HEAD * z / 2.0);
                let room = painter.with_clip_rect(r.shrink(3.0).intersect(area));
                room.text(label, Align2::LEFT_CENTER, &arm.label, FontId::monospace(type_scale::METADATA * z), ink.muted);
                if node.arms.get(k).is_some_and(|_| !flow.nodes.iter().any(|n| n.parent == Some(i) && n.arm == k)) {
                    let middle = Pos2::new(r.center().x, top + (ARM_HEAD + (arm.h - ARM_HEAD) / 2.0 - PAD / 2.0) * z);
                    room.text(middle, Align2::CENTER_CENTER, "empty", FontId::proportional(type_scale::METADATA * z), ink.muted);
                }
            }
        }
        // Text never spills out of its node.
        let head = if holder { Rect::from_min_size(r.min, egui::vec2(r.width(), HEAD_H * z)) } else { r };
        let inside = painter.with_clip_rect(head.shrink(3.0).intersect(area));
        let title_y = if port { r.height() * 0.34 } else { 20.0 * z };
        let under_y = if port { r.height() * 0.72 } else { 40.0 * z };
        inside.text(Pos2::new(r.center().x, r.min.y + title_y), Align2::CENTER_CENTER, &node.title, FontId::proportional(type_scale::BODY * z), text);
        let (under, under_colour) = match node.warnings.first() {
            Some(w) => (w.as_str(), ink.warn),
            None => (node.subtitle.as_str(), ink.muted),
        };
        inside.text(Pos2::new(r.center().x, r.min.y + under_y), Align2::CENTER_CENTER, under, FontId::monospace(type_scale::METADATA * z), under_colour);
        if node.std.is_some() {
            let corner = r.left_top() + egui::vec2(6.0 * z, 4.0 * z);
            inside.text(corner, Align2::LEFT_TOP, "std", FontId::monospace(type_scale::METADATA * z), ink.warn);
        }
        for (_, word, colour) in extras.tags.iter().filter(|t| t.0 == i) {
            let corner = r.right_top() + egui::vec2(-6.0 * z, 4.0 * z);
            inside.text(corner, Align2::RIGHT_TOP, word, FontId::monospace(type_scale::METADATA * z), *colour);
        }
        if !port {
            let names = painter.with_clip_rect(r.shrink(2.0).intersect(area));
            for (p, name) in node.inputs.iter().enumerate() {
                let (px, py) = flow.in_port(i, p);
                let tip = at(px, py);
                let settable = node.operands.get(p).is_some_and(Option::is_some);
                arrow(&painter, tip, z, wire_colour, settable);
                let shown = if name == "?" { "todo!()" } else { name.as_str() };
                names.text(tip + egui::vec2(8.0 * z, 0.0), Align2::LEFT_CENTER, shown, FontId::monospace(type_scale::METADATA * z), ink.muted);
            }
        } else if node.kind == NodeKind::Result {
            let (px, py) = flow.in_port(i, 0);
            arrow(&painter, at(px, py), z, wire_colour, true);
        }
        let used = flow.edges.iter().any(|e| e.from == i);
        if used || node.binds.is_some() {
            let (px, py) = flow.out_port(i);
            painter.circle_filled(at(px, py), 4.0 * z, wire_colour);
        }
        let hit = r.intersect(area);
        if hit.is_positive() {
            let sense = if port { egui::Sense::click() } else { egui::Sense::click_and_drag() };
            let mut response = ui.interact(hit, ui.id().with(("codegen_node", i)), sense);
            if response.dragged_by(egui::PointerButton::Primary) {
                drawn.dragged = Some((i, response.drag_delta() / z));
            }
            if response.drag_stopped_by(egui::PointerButton::Primary) {
                drawn.dropped = Some(i);
            }
            if let Support::Unsupported { reason } = &node.support {
                response = response.on_hover_text(reason.as_str());
            } else if warned {
                response = response.on_hover_text(node.warnings.join("\n"));
            }
            if response.clicked() {
                drawn.clicked = Some(i);
            }
            if response.double_clicked() {
                drawn.opened = Some(i);
            }
            let has_menu = !port || extras.methods.get(i).is_some_and(|m| !m.is_empty());
            if has_menu {
                if response.secondary_clicked() {
                    drawn.clicked = Some(i);
                }
                response.context_menu(|ui| {
                    if let Some(picked) = menu(ui, i, !port, extras) {
                        drawn.menu = Some((i, picked));
                    }
                });
            }
        }
        // Drag from a value's output port onto a call's input to rewire it.
        if node.binds.is_some() {
            let (px, py) = flow.out_port(i);
            let from = at(px, py);
            if area.contains(from) {
                let grab = Rect::from_center_size(from, Vec2::splat((18.0 * z).max(14.0)));
                let port = ui
                    .interact(grab, ui.id().with(("codegen_out", i)), egui::Sense::drag())
                    .on_hover_and_drag_cursor(egui::CursorIcon::Crosshair);
                let pointer = ui.input(|input| input.pointer.latest_pos());
                if let Some(p) = pointer {
                    if port.dragged() {
                        painter.line_segment([from, p], Stroke::new(2.0, chosen));
                    }
                    if port.drag_stopped() {
                        drawn.wired = input_at(flow, p, z, &at).map(|(to, input)| (i, to, input));
                    }
                }
            }
        }
        if matches!(node.kind, NodeKind::Block | NodeKind::Container) {
            drawn.blocks += 1;
            if greyed {
                drawn.greyed += 1;
            }
        }
    }
    // Wires last, so a container's fill never hides them.
    for edge in &flow.edges {
        let lit = selected == Some(edge.from) || selected == Some(edge.to);
        wire(&painter, flow, edge, &at, z, lit, &ink);
        drawn.wires += 1;
    }
    overview(ui, flow, camera, area, &ink, chosen);
    drawn
}

/// One wire. Mutable access is red and dashed; a type that no longer fits
/// is dotted and says so.
fn wire(painter: &egui::Painter, flow: &Flow, edge: &Edge, at: &impl Fn(f32, f32) -> Pos2, z: f32, lit: bool, ink: &Ink) {
    let points: Vec<Pos2> = flow.route(edge).iter().map(|p| at(p.0, p.1)).collect();
    let width = if lit { 3.0 } else { 1.5 };
    let (colour, dash) = if edge.broken {
        (ink.warn, Some((2.0, 4.0)))
    } else if edge.mutable {
        (ink.error, Some((8.0, 4.0)))
    } else {
        (ink.text, None)
    };
    let stroke = Stroke::new(width, colour);
    match dash {
        Some((on, off)) => {
            painter.extend(egui::Shape::dashed_line(&points, stroke, on, off));
        }
        None => {
            for pair in points.windows(2) {
                painter.line_segment([pair[0], pair[1]], stroke);
            }
        }
    }
    if edge.broken {
        if let Some(end) = points.last() {
            painter.text(*end + egui::vec2(-14.0 * z, -4.0 * z), Align2::RIGHT_BOTTOM, "wrong type", FontId::proportional(type_scale::METADATA * z), colour);
        }
    }
}

/// The point of the diagram under screen position `p`.
pub fn to_diagram(camera: &Camera, area: Rect, p: Pos2) -> (f32, f32) {
    let q = (p - area.min - camera.pan) / camera.zoom;
    (q.x, q.y)
}

/// The settable input under `p`: on the port or on its name beside it. The
/// innermost node wins.
fn input_at(flow: &Flow, p: Pos2, z: f32, at: &impl Fn(f32, f32) -> Pos2) -> Option<(usize, usize)> {
    flow.nodes.iter().enumerate().rev().find_map(|(i, n)| {
        n.operands.iter().enumerate().filter(|(_, o)| o.is_some()).find_map(|(k, _)| {
            let (x, y) = flow.in_port(i, k);
            let tip = at(x, y);
            let slot = Rect::from_min_max(tip - egui::vec2(14.0, 12.0 * z), tip + egui::vec2(100.0 * z, 12.0 * z));
            slot.contains(p).then_some((i, k))
        })
    })
}

const OVERVIEW: Vec2 = egui::vec2(160.0, 90.0);

/// A small map of the whole diagram with the part in view outlined; click or
/// drag it to move there. Shown only when something is out of view.
fn overview(ui: &mut egui::Ui, flow: &Flow, camera: &mut Camera, area: Rect, ink: &Ink, chosen: Color32) {
    let (min, max) = flow.bounds();
    let z = camera.zoom;
    let view = Rect::from_min_size((-camera.pan / z).to_pos2(), area.size() / z);
    let all = Rect::from_min_max(Pos2::new(min.0, min.1), Pos2::new(max.0, max.1));
    if view.contains_rect(all) || area.width() < 2.0 * OVERVIEW.x {
        return;
    }
    let frame = Rect::from_min_size(area.left_bottom() + egui::vec2(8.0, -OVERVIEW.y - 8.0), OVERVIEW);
    let scale = ((OVERVIEW.x - 8.0) / all.width()).min((OVERVIEW.y - 8.0) / all.height());
    let to_map = |p: Pos2| frame.min + Vec2::splat(4.0) + (p - all.min) * scale;
    let painter = ui.painter_at(frame);
    painter.rect_filled(frame, 4.0, ink.backing);
    painter.rect_stroke(frame, 4.0, Stroke::new(1.0, ink.border), egui::StrokeKind::Inside);
    for n in &flow.nodes {
        let r = Rect::from_min_size(to_map(Pos2::new(n.x, n.y)), egui::vec2(n.w, n.h) * scale);
        if n.kind == NodeKind::Container {
            painter.rect_stroke(r, 1.0, Stroke::new(1.0, ink.muted), egui::StrokeKind::Inside);
        } else {
            painter.rect_filled(r, 1.0, ink.muted);
        }
    }
    painter.rect_stroke(Rect::from_min_max(to_map(view.min), to_map(view.max)), 1.0, Stroke::new(1.5, chosen), egui::StrokeKind::Inside);
    let response = ui.interact(frame, ui.id().with("codegen_overview"), egui::Sense::click_and_drag());
    if let Some(p) = response.interact_pointer_pos() {
        let wanted = all.min + (p - frame.min - Vec2::splat(4.0)) / scale;
        camera.pan = area.size() * 0.5 - wanted.to_vec2() * z;
    }
}

/// An input arrowhead with its point on `tip`: filled where a value can be
/// wired, outlined where it cannot.
fn arrow(painter: &egui::Painter, tip: Pos2, z: f32, colour: Color32, settable: bool) {
    let back = tip - egui::vec2(9.0 * z, 0.0);
    let (fill, line) = if settable { (colour, Stroke::NONE) } else { (Color32::TRANSPARENT, Stroke::new(1.0, colour)) };
    painter.add(egui::Shape::convex_polygon(vec![tip, back + egui::vec2(0.0, 6.0 * z), back - egui::vec2(0.0, 6.0 * z)], fill, line));
}

#[cfg(test)]
mod tests {
    use super::*;
    use kovan_codegen::project::canvas_flow::{context_of, flow};

    fn diagram() -> Flow {
        let src = "fn g(a: f64) -> f64 { a }\nfn f(mut x: f64) -> f64 { let y = g(x); println!(\"{}\", y); if y > 0.0 { x += y; } y * 2.0 }\n";
        match flow(src, "f", &context_of(&[("src/lib.rs".to_string(), src.to_string())])) {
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
                drawn = canvas_ui(ui, &flow, &mut camera, Some(1), &[], &Extras::default());
            });
        });
        assert_eq!((drawn.blocks, drawn.greyed, drawn.wires), (5, 1, flow.edges.len()));
        assert_eq!(camera.zoom, READABLE_ZOOM, "the first view stays readable");
        assert_eq!(camera.fit, None);
        camera.fit = Some(MIN_ZOOM);
        camera.fit_to(&flow, egui::vec2(500.0, 300.0), MIN_ZOOM);
        assert!(camera.zoom < READABLE_ZOOM, "Fit shows it all: {}", camera.zoom);
    }

    #[test]
    fn a_wire_dragged_from_a_value_to_a_call_input_is_reported() {
        let flow = diagram();
        let ctx = egui::Context::default();
        let mut camera = Camera { pan: egui::vec2(20.0, 60.0), zoom: 1.0, fit: None };
        let param = match flow.nodes.iter().position(|n| n.binds.as_deref() == Some("x")) {
            Some(i) => i,
            None => panic!("no x"),
        };
        let call = match flow.nodes.iter().position(|n| n.title == "g") {
            Some(i) => i,
            None => panic!("no call"),
        };
        let mut drawn = CanvasDrawn::default();
        let mut origin = Pos2::ZERO;
        let mut frame = |camera: &mut Camera, events: Vec<egui::Event>, time: f64| {
            let input = egui::RawInput { time: Some(time), screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 500.0))), events, ..Default::default() };
            let _ = ctx.run_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    origin = ui.cursor().min;
                    drawn = canvas_ui(ui, &flow, camera, None, &[], &Extras::default());
                });
            });
            (drawn.wired, origin)
        };
        let (_, origin) = frame(&mut camera, Vec::new(), 0.0);
        let on = |p: (f32, f32)| origin + camera.pan + egui::vec2(p.0, p.1);
        let (from, to) = (on(flow.out_port(param)), on(flow.in_port(call, 0)));
        let button = |pos: Pos2, pressed: bool| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(&mut camera, vec![egui::Event::PointerMoved(from), button(from, true)], 0.1);
        frame(&mut camera, vec![egui::Event::PointerMoved(to)], 0.2);
        let (wired, _) = frame(&mut camera, vec![button(to, false)], 0.3);
        assert_eq!(wired, Some((param, call, 0)));
    }

    #[test]
    fn pressing_the_overview_moves_the_view_there() {
        let flow = diagram();
        let ctx = egui::Context::default();
        let mut camera = Camera { pan: egui::vec2(0.0, 0.0), zoom: 2.0, fit: None };
        let mut area = Rect::ZERO;
        let mut frame = |camera: &mut Camera, events: Vec<egui::Event>, time: f64| {
            let input = egui::RawInput { time: Some(time), screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(600.0, 400.0))), events, ..Default::default() };
            let _ = ctx.run_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    area = canvas_ui(ui, &flow, camera, None, &[], &Extras::default()).area.unwrap_or(Rect::ZERO);
                });
            });
            area
        };
        let area = frame(&mut camera, Vec::new(), 0.0);
        // The right-hand end of the map.
        let at = area.left_bottom() + egui::vec2(8.0 + OVERVIEW.x - 6.0, -8.0 - OVERVIEW.y / 2.0);
        let button = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
        frame(&mut camera, vec![egui::Event::PointerMoved(at), button], 0.1);
        assert!(camera.pan.x < -100.0, "the view moved right: {:?}", camera.pan);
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
