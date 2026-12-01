//! The v1.1 plant view: the whole HTR-10 plant, driven by this simulator's
//! running model.
//!
//! It replaced the v1 schematic on screen on 2026-09-22 (maintainer
//! direction). The drawing itself is the engine's
//! `components::htr10_plant::draw_htr10_plant`, the same one the widget
//! studio's HTR-10 page uses; this module only fills it from the
//! [`HtgrSnapshot`] each frame. So everything that moves or colours here is
//! the model's state:
//!
//! | on screen | from the snapshot |
//! |---|---|
//! | pebble bed | fuel temperature |
//! | helium in / out, vessel wall | core inlet / outlet temperature |
//! | reflector | bed (graphite) temperature |
//! | control rods | operator command, slewed like v1, with the scram floor |
//! | helium tracers | helium mass flow and ~~residence time~~ **each run's own transit time** (2026-10-01; see below) |
//! | main steam / feedwater / condensate | SG steam outlet; (p, h) flashes as in v1 |
//! | turbine rotor | shaft speed |
//! | condenser | exhaust quality, condensate temperature, cooling water |
//! | secondary tracers | secondary mass flow and ~~residence time~~ **each run's own transit time** (2026-10-01) |
//! | feed pump rotor | feedwater (secondary) mass flow, by the affinity law |
//!
//! One thing is not model state, and is stated rather than invented: the bed
//! height is the equilibrium loading, since the model has no bed-height
//! variable. ~~The feed pump draws stationary, because this plant has no pump
//! shaft-speed model.~~ **CHANGED 2026-09-22**: the pump now turns at a speed
//! derived from the feedwater flow; see [`feed_pump_speed`] for the relation
//! and its one assumed number.
//!
//! **Tracer timings (CORRECTED 2026-10-01).** ~~Every helium pass carries the
//! primary train, advanced with the whole-loop residence time~~ -- that was
//! `inventory / m_dot`, about 49 s at rated flow since gh:#403, so the coaxial
//! duct and every other drawn pass took ~49 s to cross. Each pass now carries
//! the train for its own timing ([`SchematicTracers`]): downcomer and top cold
//! plenum the RPV-annuli CV, risers the published borehole volume, hot plenum,
//! hot duct, SG hot elbow and SG centre riser the hot-duct CV, coaxial cold
//! annulus and SG cold legs the cold-duct CV, SG shell side and coil the
//! exchanger's own helium and water arrays, and the secondary pipes and SG
//! nozzles their own lines.
//!
//! **Offline demonstration only**, per the workspace `RESPONSIBLE_USE.md`.

use super::schematic::{feed_and_condensate_temps, SchematicTracers, DISPLAY_MAX_K, DISPLAY_MIN_K};
use super::state::HtgrSnapshot;
use crate::physics::secondary_loop::COOLING_WATER_INLET_K;
use egui::Ui;
use outram_park_digital_twin_engine::animation::control_rod_drive::ControlRodDrive;
use outram_park_digital_twin_engine::components::control_rod_drive::slewed_control_rod_insertion;
use outram_park_digital_twin_engine::components::htr10_plant::{
    draw_htr10_plant, SecondaryLoopView, SecondaryTracers,
};
use outram_park_digital_twin_engine::components::htr10_reactor_schematic::{
    advanced_pebble_handling, pebble_handling_id, EQUILIBRIUM_BED_HEIGHT_CM,
};
use outram_park_digital_twin_engine::components::{Htr10ReactorSchematic, Htr10SteamGeneratorVisual};
use uom::si::angular_velocity::{radian_per_second, revolution_per_minute};
use uom::si::ratio::ratio;
use uom::si::f64::{AngularVelocity, MassRate, ThermodynamicTemperature, Time};
use uom::si::mass_rate::kilogram_per_second;
use uom::si::thermodynamic_temperature::kelvin;
use uom::si::time::second;

/// Feed-pump shaft speed at the published nominal feedwater flow, rpm.
///
/// **An assumed number, not HTR-10 data**: the plant-data sources used here
/// do not publish the feedwater pump's speed. 2950 rpm is a two-pole
/// induction motor on a 50 Hz grid (3000 rpm synchronous, less about 1.7 %
/// slip), the usual drive for a small boiler feed pump. China's grid is
/// 50 Hz, the same grid behind the turbine's 3000 rpm. Replace it if a
/// published figure turns up. Chosen by the maintainer (2026-09-22) over a
/// slowed display rate, knowing it strobes at screen frame rates.
const RATED_FEED_PUMP_SPEED_RPM: f64 = 2950.0;

/// Feed-pump shaft speed for a feedwater mass flow `flow`.
///
/// **Pump affinity law**, flow proportional to speed (Q/Q_rated = N/N_rated),
/// anchored at the published nominal flow
/// ([`crate::physics::secondary_loop::nominal_secondary_flow`], 12.5 t/h) and
/// [`RATED_FEED_PUMP_SPEED_RPM`]. Zero flow stops the pump and a negative flow
/// turns it backwards, so the rotor follows the flow's sign like every other
/// animation in this engine.
///
/// **Limitation, stated:** the affinity law is exact only between similar
/// operating points, which holds for a friction-dominated system. A feed pump
/// working against a boiler's static head changes speed less than
/// proportionally with flow, so this overstates the speed swing. The plant
/// has no pump model or pump curve to do better with: this drives the
/// picture, not a hydraulic calculation.
fn feed_pump_speed(flow: MassRate) -> AngularVelocity {
    let nominal = crate::physics::secondary_loop::nominal_secondary_flow();
    let rated = AngularVelocity::new::<revolution_per_minute>(RATED_FEED_PUMP_SPEED_RPM);
    rated * (flow / nominal).get::<ratio>()
}

fn k(value_k: f64) -> ThermodynamicTemperature {
    ThermodynamicTemperature::new::<kelvin>(value_k)
}

/// Vessel width, points, that the zoom readout calls 100 %: the width at which
/// the plant's labels are drawn at their tuned 13.5 pt (labels scale with the
/// drawing).
const NOMINAL_VESSEL_WIDTH: f32 =
    outram_park_digital_twin_engine::components::htr10_reactor_schematic::LABEL_REFERENCE_VESSEL_WIDTH;
/// Zoom limits, as drawn vessel width in points. Below the minimum the labels
/// crowd the artwork; above the maximum the canvas gets unwieldy to pan.
///
/// ~~`MIN_VESSEL_WIDTH = 120`~~ **CHANGED 2026-10-27 (gh:#986)** to 60. At
/// 120 the plant could not fit a phone: in Chromium at 390 px, Fit stopped
/// at exactly 120 (the "55 %" readout) with the plant clipped on both
/// sides, so the reader could not see the whole machine without panning —
/// and the mobile-first rule requires Reset to *centre and fit*. The labels
/// do crowd below 120, which is the trade: on a phone the whole plant comes
/// first and the thumb-sized `+` makes the labels readable, whereas a plant
/// that will not fit cannot be fixed by the reader at all. On a desktop Fit
/// never comes near this floor, so only small screens see the change.
const MIN_VESSEL_WIDTH: f32 = 60.0;
const MAX_VESSEL_WIDTH: f32 = 1500.0;
/// Factor one press of the zoom buttons changes the scale by.
const ZOOM_STEP: f32 = 1.25;

/// First-frame guess at the plant canvas size per point of vessel width,
/// replaced by the measured value after the first draw. Only a starting point:
/// a wrong guess costs one frame at the wrong scale.
const FIRST_GUESS_CANVAS_PER_VESSEL_WIDTH: egui::Vec2 = egui::Vec2::new(5.0, 1.8);

/// How far past each edge of the plant the view can pan, as a fraction of the
/// viewport (maintainer direction, 2026-09-22): enough to bring any corner of
/// the plant towards the middle of the screen to focus on it. A viewing
/// margin, nothing physical.
const PAN_MARGIN_FRACTION: f32 = 0.4;

/// Frames to hold the view centred after it opens or Fit is pressed. The
/// first frame draws at the guessed canvas size and the second at the
/// measured one, so centring on one frame alone would centre the guess.
const RECENTRE_FRAMES: u8 = 2;

/// The plant view's zoom and pan, kept in egui memory between frames.
#[derive(Clone, Copy)]
struct PlantZoom {
    /// Drawn vessel width chosen by the operator, points; `None` fits the
    /// whole plant to the viewport (the starting view, and what the Fit
    /// button returns to).
    vessel_width: Option<f32>,
    /// Canvas size per point of vessel width, measured on the last draw.
    canvas_per_vessel_width: egui::Vec2,
    /// Frames left for which the view is scrolled to centre the plant.
    recentre_frames: u8,
    /// Vessel width, scroll offset and viewport of the last frame drawn, so a
    /// zoom can keep the point at the middle of the view where it is.
    last_vessel_width: f32,
    last_offset: egui::Vec2,
    last_viewport: egui::Vec2,
}

impl Default for PlantZoom {
    fn default() -> Self {
        Self {
            vessel_width: None,
            canvas_per_vessel_width: FIRST_GUESS_CANVAS_PER_VESSEL_WIDTH,
            recentre_frames: RECENTRE_FRAMES,
            last_vessel_width: 0.0,
            last_offset: egui::Vec2::ZERO,
            last_viewport: egui::Vec2::ZERO,
        }
    }
}

/// The vessel width that makes the whole plant fit inside `viewport`.
///
/// The layout is linear in vessel width (every dimension is a multiple of it),
/// so the canvas the last frame measured, divided by the vessel width it was
/// drawn at, gives the canvas per unit vessel width, and the fit follows from
/// the tighter of the two axes. This is a drawing scale, nothing physical.
fn fitted_vessel_width(viewport: egui::Vec2, canvas_per_vessel_width: egui::Vec2) -> f32 {
    let fit_x = viewport.x / canvas_per_vessel_width.x;
    let fit_y = viewport.y / canvas_per_vessel_width.y;
    let fit = fit_x.min(fit_y);
    if fit.is_finite() {
        fit.clamp(MIN_VESSEL_WIDTH, MAX_VESSEL_WIDTH)
    } else {
        NOMINAL_VESSEL_WIDTH
    }
}

/// Where the plant sits inside the scrollable content: a margin of
/// [`PAN_MARGIN_FRACTION`] of the viewport on every side, widened further to
/// centre a plant too small to fill the viewport even with that margin.
/// Returns (top-left margin, total content size).
fn content_layout(plant: egui::Vec2, viewport: egui::Vec2) -> (egui::Vec2, egui::Vec2) {
    let pad = PAN_MARGIN_FRACTION * viewport;
    let content = plant + 2.0 * pad;
    let extra = ((viewport - content) * 0.5).max(egui::Vec2::ZERO);
    (pad + extra, content + 2.0 * extra)
}

/// The four zoom controls: the desktop row's buttons, and what the browser's
/// + / − / Reset overlay maps onto (Reset = Fit).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZoomAction {
    Out,
    In,
    Fit,
    Nominal,
}

impl ZoomAction {
    /// Button text and action, in screen order.
    const BUTTONS: [(&'static str, ZoomAction); 4] =
        [(" - ", ZoomAction::Out), (" + ", ZoomAction::In), ("Fit", ZoomAction::Fit), ("100 %", ZoomAction::Nominal)];

    /// Apply to `zoom`, the plant being drawn at vessel width `current`.
    fn apply(self, zoom: &mut PlantZoom, current: f32) {
        match self {
            ZoomAction::Out => zoom.vessel_width = Some(current / ZOOM_STEP),
            ZoomAction::In => zoom.vessel_width = Some(current * ZOOM_STEP),
            ZoomAction::Fit => {
                zoom.vessel_width = None;
                zoom.recentre_frames = RECENTRE_FRAMES;
            }
            ZoomAction::Nominal => zoom.vessel_width = Some(NOMINAL_VESSEL_WIDTH),
        }
    }
}

/// Draw the v1.1 plant from this frame's `snapshot`, with the application's
/// tracer trains, in a pan-and-zoom viewport.
///
/// Panning follows the CIET educational simulator's main page: a
/// `ScrollArea::both` with always-visible bars that also pans on drag. The
/// plant carries a margin of [`PAN_MARGIN_FRACTION`] of the viewport on every
/// side, so any part of it can be brought towards the middle of the screen.
/// It opens centred. Zoom redraws the plant at a different vessel width, so it
/// stays crisp at any scale, and keeps the middle of the view where it was:
/// the -/+ buttons, Ctrl + scroll over the drawing, Fit (the whole plant in
/// view, centred) and 100 %. Labels keep a constant size at every zoom.
pub fn draw_plant_v1_1(ui: &mut Ui, snapshot: &HtgrSnapshot, tracers: &SchematicTracers) {
    draw_plant_with(ui, snapshot, tracers, None);
}

/// The plant's pan-and-zoom viewport over everything `ui` has left, with no
/// zoom controls of its own: the browser demo draws dhoby-ghaut's + / − /
/// Reset over it, as every web demo does (2026-10-27, maintainer: "a similar
/// UI to the htr10 keff demo"), and passes the button pressed last frame as
/// `action` (Reset is [`ZoomAction::Fit`]).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn draw_plant_viewport(ui: &mut Ui, snapshot: &HtgrSnapshot, tracers: &SchematicTracers, action: Option<ZoomAction>) {
    draw_plant_with(ui, snapshot, tracers, Some(action));
}

/// `external`: `None` draws the zoom row above the viewport (the desktop);
/// `Some(action)` leaves the controls to the caller and applies `action`.
fn draw_plant_with(ui: &mut Ui, snapshot: &HtgrSnapshot, tracers: &SchematicTracers, external: Option<Option<ZoomAction>>) {
    let zoom_id = ui.id().with("htr10_plant_zoom");
    let mut zoom: PlantZoom = ui.ctx().data(|d| d.get_temp(zoom_id)).unwrap_or_default();

    // The controls go above the viewport, so the viewport is what is left.
    let current = zoom.vessel_width.unwrap_or_else(|| {
        // Estimated before the controls are drawn, then corrected below.
        fitted_vessel_width(ui.available_size(), zoom.canvas_per_vessel_width)
    });
    // The desktop's zoom row sits above the viewport; the browser draws its
    // own buttons over the drawing and hands in what was pressed.
    match external {
        None => {
            ui.horizontal_wrapped(|ui| {
                ui.label("Plant zoom:");
                for (text, action) in ZoomAction::BUTTONS {
                    if ui.button(text).clicked() {
                        action.apply(&mut zoom, current);
                    }
                }
                ui.label(format!("{:.0} %", 100.0 * current / NOMINAL_VESSEL_WIDTH));
                ui.separator();
                ui.small("Drag or use the scroll bars to pan; Ctrl + scroll over the plant to zoom.");
            });
        }
        Some(Some(action)) => action.apply(&mut zoom, current),
        Some(None) => {}
    }

    let viewport = ui.available_size();
    // A resized window re-centres a fitted view; a zoomed one keeps its place.
    if zoom.vessel_width.is_none() && viewport != zoom.last_viewport {
        zoom.recentre_frames = zoom.recentre_frames.max(1);
    }
    let vessel_width = zoom
        .vessel_width
        .unwrap_or_else(|| fitted_vessel_width(viewport, zoom.canvas_per_vessel_width))
        .clamp(MIN_VESSEL_WIDTH, MAX_VESSEL_WIDTH);
    let plant = zoom.canvas_per_vessel_width * vessel_width;
    let (margin, content) = content_layout(plant, viewport);

    // The scroll offset to force this frame, if any: centred on open and on
    // Fit; otherwise, after a zoom, the offset that keeps the plant point at
    // the middle of the view where it was.
    let offset = if zoom.recentre_frames > 0 {
        zoom.recentre_frames -= 1;
        Some(((content - viewport) * 0.5).max(egui::Vec2::ZERO))
    } else if zoom.last_vessel_width > 0.0 && vessel_width != zoom.last_vessel_width {
        let (last_margin, _) = content_layout(
            zoom.canvas_per_vessel_width * zoom.last_vessel_width,
            zoom.last_viewport,
        );
        let middle = zoom.last_offset + 0.5 * zoom.last_viewport;
        let on_plant = (middle - last_margin) * (vessel_width / zoom.last_vessel_width);
        Some((margin + on_plant - 0.5 * viewport).max(egui::Vec2::ZERO))
    } else {
        None
    };

    let mut area = egui::ScrollArea::both()
        .id_salt("htr10_plant_viewport")
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .scroll_source(egui::scroll_area::ScrollSource::ALL);
    if let Some(offset) = offset {
        area = area.scroll_offset(offset);
    }
    let output = area.show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        ui.add_space(margin.y);
        let canvas = ui
            .horizontal(|ui| {
                ui.add_space(margin.x);
                let canvas = draw_plant_at(ui, snapshot, tracers, vessel_width);
                ui.add_space(content.x - margin.x - canvas.width());
                canvas
            })
            .inner;
        ui.add_space(content.y - margin.y - canvas.height());
        canvas
    });
    zoom.canvas_per_vessel_width = output.inner.size() / vessel_width;
    zoom.last_vessel_width = vessel_width;
    zoom.last_offset = output.state.offset;
    zoom.last_viewport = viewport;

    // Ctrl + scroll over the viewport zooms the plant (egui reports it as a
    // zoom delta, not a scroll, so it does not also pan).
    if ui.rect_contains_pointer(output.inner_rect) {
        let factor = ui.input(|i| i.zoom_delta());
        if factor != 1.0 {
            zoom.vessel_width =
                Some((vessel_width * factor).clamp(MIN_VESSEL_WIDTH, MAX_VESSEL_WIDTH));
        }
    }
    if let Some(width) = zoom.vessel_width.as_mut() {
        *width = width.clamp(MIN_VESSEL_WIDTH, MAX_VESSEL_WIDTH);
    }
    ui.ctx().data_mut(|d| d.insert_temp(zoom_id, zoom));
}

/// Draw the plant at a drawn vessel width of `vessel_width` points, returning
/// the canvas it allocated.
fn draw_plant_at(
    ui: &mut Ui,
    snapshot: &HtgrSnapshot,
    tracers: &SchematicTracers,
    vessel_width: f32,
) -> egui::Rect {
    let (min_t, max_t) = (k(DISPLAY_MIN_K), k(DISPLAY_MAX_K));
    let t = *tracers;

    // The rods: the operator's command slewed at the drive speed, with the
    // protection system's scram insertion as a floor, exactly as v1 draws them
    // (see that module's section 4 for why the scram is not slewed twice).
    let commanded = snapshot.control_rod_insertion_fraction;
    let slewed = slewed_control_rod_insertion(
        ui.ctx(),
        ui.id().with("htr10_control_rod_bank"),
        commanded,
        ControlRodDrive::htr10(commanded),
    );
    let rods = slewed.max(snapshot.scram_insertion_fraction as f32);

    let pebbles = advanced_pebble_handling(ui.ctx(), pebble_handling_id());

    // ~~Every helium pass carries the primary train: one loop, one flow, one
    // residence time.~~ Each pass carries its own run's train (2026-10-01; see
    // `SchematicTracers` for which runs share a timing and why).
    let reactor = Htr10ReactorSchematic::new(
        Htr10ReactorSchematic::native_size(vessel_width),
        min_t,
        max_t,
        k(snapshot.fuel_temperature_k),
        k(snapshot.core_inlet_temp_k),
        k(snapshot.core_outlet_temp_k),
        k(snapshot.bed_temperature_k),
        k(snapshot.core_inlet_temp_k),
    )
    .with_control_rod_frac(rods)
    .with_bed_height_cm(EQUILIBRIUM_BED_HEIGHT_CM)
    .with_downcomer_tracer(t.rpv_annuli)
    .with_riser_tracer(t.riser)
    .with_plenum_tracer(t.hot_duct)
    .with_cold_plenum_tracer(t.rpv_annuli)
    .with_hot_duct_tracer(t.hot_duct)
    .with_cold_duct_tracer(t.cold_duct)
    // ── Pebble handling: the DRAWING only (GitHub issue #347) ────────────
    //
    // The refuelling chute and the defuelling route are already drawn by this
    // widget, and `animation::PebbleHandling` already owns the transit
    // kinematics, so the [Add pebble] / [Remove pebble] buttons in the controls
    // panel reach them through the engine's shared helper rather than through
    // anything of this simulator's own. Nothing here touches a physical
    // quantity: the bed inventory stays at the derived
    // `physics::pebble_bed::pebble_count()`, and so do the filling fraction,
    // thermal mass, heat-transfer area, reactivity and every time constant.
    //
    // **Animation-only was the maintainer's call, 2026-09-27** -- permitted
    // route 1 of the two in this crate's `CLAUDE.md` ("the maintainer asked for
    // it"), recorded so a later reader does not "fix" it back into physics. The
    // two options NOT taken (an operator-commanded `pebble_count()`, and real
    // online refuelling with burnup) are recorded in #347.
    //
    // The state is parked in the `egui` context, not on the app struct, because
    // the buttons are in a different panel from this drawing -- see
    // `pebble_handling_id`. `advanced_pebble_handling` steps it at most once
    // per frame regardless of which panel gets there first.
    .with_refuel_pebbles(pebbles.refuel_transits().clone())
    .with_defuel_pebbles(pebbles.defuel_transits().clone())
    .with_helium_opacity(helium_opacity(snapshot.primary_pressure_mpa));

    let (feedwater_temp, condensate_temp) = feed_and_condensate_temps(snapshot);
    let steam_temp = k(snapshot.sg_steam_outlet_temp_k);
    let make_sg = |size| {
        Htr10SteamGeneratorVisual::new(
            size,
            min_t,
            max_t,
            k(snapshot.core_outlet_temp_k),
            k(snapshot.ihx_outlet_temp_k),
            feedwater_temp,
            steam_temp,
        )
        .with_helium_opacity(helium_opacity(snapshot.primary_pressure_mpa))
        .with_riser_tracer(t.hot_duct)
        .with_shell_gas_tracer(t.sg_shell)
        .with_coil_water_tracer(t.sg_tube)
        .with_feedwater_tracer(t.feedwater)
        .with_steam_tracer(t.main_steam)
        .with_duct_inlet_tracers(t.hot_duct, t.cold_duct)
    };

    let secondary = SecondaryLoopView {
        steam_temp,
        feedwater_temp,
        condensing_temp: condensate_temp,
        exhaust_quality: snapshot.steam_quality_after_turbine,
        cooling_water_inlet_temp: k(COOLING_WATER_INLET_K),
        cooling_water_outlet_temp: k(snapshot.cooling_water_outlet_temp_k),
        mass_flow: MassRate::new::<kilogram_per_second>(snapshot.secondary_mass_flow_kg_per_s),
        // Informational only: the tracer trains below are already advanced,
        // each with its own line's transit time; this field does not move
        // them. The whole-piping figure is what the shared view type carries.
        pipe_residence_time: Time::new::<second>(snapshot.secondary_residence_time_s),
        turbine_speed: AngularVelocity::new::<radian_per_second>(snapshot.shaft_speed_rad_per_s),
        pump_speed: feed_pump_speed(MassRate::new::<kilogram_per_second>(
            snapshot.secondary_mass_flow_kg_per_s,
        )),
        simulation_time: Time::new::<second>(snapshot.sim_time_s),
        tracers: SecondaryTracers {
            main_steam: t.main_steam,
            exhaust: t.exhaust,
            condensate: t.feedwater,
            feed: t.feedwater,
        },
        min_temp: min_t,
        max_temp: max_t,
    };

    draw_htr10_plant(ui, reactor, make_sg, &secondary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Vec2;

    /// Each zoom control does what its label says, from either layout: the
    /// steps are inverse, Fit hands back to the fit and re-centres, 100 %
    /// is the nominal width.
    #[test]
    fn the_zoom_controls_step_fit_and_reset() {
        let mut z = PlantZoom::default();
        ZoomAction::In.apply(&mut z, 200.0);
        assert_eq!(z.vessel_width, Some(200.0 * ZOOM_STEP));
        let zoomed_in = z.vessel_width.unwrap();
        ZoomAction::Out.apply(&mut z, zoomed_in);
        assert!((z.vessel_width.unwrap() - 200.0).abs() < 1e-4);
        z.recentre_frames = 0;
        ZoomAction::Fit.apply(&mut z, 200.0);
        assert_eq!((z.vessel_width, z.recentre_frames), (None, RECENTRE_FRAMES));
        ZoomAction::Nominal.apply(&mut z, 77.0);
        assert_eq!(z.vessel_width, Some(NOMINAL_VESSEL_WIDTH));
        assert_eq!(ZoomAction::BUTTONS.map(|b| b.1), [ZoomAction::Out, ZoomAction::In, ZoomAction::Fit, ZoomAction::Nominal]);
    }

    /// The feed pump follows the feedwater flow by the affinity law: rated
    /// speed at the published nominal flow, half speed at half flow, stopped
    /// at zero flow, backwards for a reversed flow.
    #[test]
    fn the_feed_pump_speed_is_proportional_to_the_feedwater_flow() {
        let nominal = crate::physics::secondary_loop::nominal_secondary_flow();
        let rpm = |flow: MassRate| feed_pump_speed(flow).get::<revolution_per_minute>();
        assert!((rpm(nominal) - RATED_FEED_PUMP_SPEED_RPM).abs() < 1e-9);
        assert!((rpm(0.5 * nominal) - 0.5 * RATED_FEED_PUMP_SPEED_RPM).abs() < 1e-9);
        assert_eq!(rpm(0.0 * nominal), 0.0);
        assert!(rpm(-1.0 * nominal) < 0.0);
    }

    /// The plant can be panned 40 % of the viewport past each edge, and a
    /// plant too small to fill the viewport even with that margin is centred.
    #[test]
    fn the_pan_margin_is_forty_percent_of_the_viewport_and_centres_small_plants() {
        let viewport = Vec2::new(1000.0, 600.0);

        // A plant that just fills the viewport: 400 x 240 of margin a side.
        let (margin, content) = content_layout(viewport, viewport);
        assert_eq!(margin, Vec2::new(400.0, 240.0));
        assert_eq!(content, Vec2::new(1800.0, 1080.0));

        // A plant much smaller than the viewport sits in the middle of it.
        let plant = Vec2::new(100.0, 60.0);
        let (margin, content) = content_layout(plant, viewport);
        assert_eq!(content, viewport, "no scroll range for a tiny plant");
        assert_eq!(margin + 0.5 * plant, 0.5 * viewport, "centred");
    }
}

/// Faintest the helium is drawn, `[0, 1]`: **a drawing choice with no
/// physical counterpart** (gh:#2020), so a fully depressurised channel still
/// reads as a channel rather than vanishing. It is reached only below
/// 0.45 MPa, so it does not touch the published blowdown's ~0.86 MPa end
/// state (gh:#2019).
pub const HELIUM_OPACITY_FLOOR: f32 = 0.15;

/// How solidly the schematic draws the primary helium (its temperature
/// fills and tracer marks), from the primary pressure (gh:#2020).
///
/// **Proportional to the pressure over the design 3.0 MPa.** At the fixed
/// primary volume and a given temperature the helium's density, and so the
/// amount of gas the channel holds, goes as the pressure, so the fade is a
/// readout of how much gas is left, derived from physics as the crate's
/// animation rule requires (`physics::HtgrPlant::primary_pressure`). Floored
/// at [`HELIUM_OPACITY_FLOOR`]; a pressure not yet computed (`NAN`, before
/// the first step) draws solid.
pub fn helium_opacity(pressure_mpa: f64) -> f32 {
    if pressure_mpa.is_nan() {
        return 1.0;
    }
    let design = crate::physics::primary_loop::loop_pressure_pa() / 1.0e6;
    ((pressure_mpa / design) as f32).clamp(HELIUM_OPACITY_FLOOR, 1.0)
}

#[cfg(test)]
mod helium_opacity_tests {
    use super::*;

    /// The fade follows the pressure (gh:#2020): solid at the design 3.0
    /// MPa and before the first step, one third at 1.0 MPa, floored when
    /// fully vented. A harness check on the drawing map, not physics V&V.
    #[test]
    fn the_helium_fades_in_proportion_to_the_pressure() {
        assert_eq!(helium_opacity(3.0), 1.0);
        assert_eq!(helium_opacity(f64::NAN), 1.0);
        assert!((helium_opacity(1.0) - 1.0 / 3.0).abs() < 1e-6);
        assert_eq!(helium_opacity(0.101325), HELIUM_OPACITY_FLOOR);
        assert_eq!(helium_opacity(5.0), 1.0);
    }
}
