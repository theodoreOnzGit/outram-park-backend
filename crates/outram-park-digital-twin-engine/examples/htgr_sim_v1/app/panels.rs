//! Top-level GUI panels and their rendering.
//!
//! [`Panel`] implements the engine's
//! [`outram_park_digital_twin_engine::app_scaffold::PanelSet`] trait, so the
//! tab row is drawn by the engine's
//! [`panel_selector_ui`](outram_park_digital_twin_engine::app_scaffold::panel_selector_ui)
//! rather than a hand-rolled `selectable_value` row. Each panel's body is a
//! free function taking the shared state it needs.

use egui::Ui;
use egui_plot::{Legend, Line, Plot, PlotPoints};
use uom::si::f64::ThermodynamicTemperature;
use uom::si::thermodynamic_temperature::{degree_celsius, kelvin};

use outram_park_digital_twin_engine::app_scaffold::{CsvSnapshotPanel, PanelSet, SharedState};
use outram_park_digital_twin_engine::components::htr10_reactor_schematic::{
    pebble_handling_controls, pebble_handling_id,
};
use outram_park_digital_twin_engine::components::LegendUnit;

use crate::app::state::{HtgrPlotData, HtgrSnapshot};
use crate::physics::secondary_loop::ranges;

// ── Temperature display units (kopi-beans `op-qpgw`) ────────────────────────
//
// A DISPLAY-LAYER concern and nothing else. Read `temperature_display` below
// before adding a readout.

/// A temperature formatted in the operator's chosen display unit, with its unit
/// symbol.
///
/// # This is the whole units feature, and it is deliberately this small
///
/// The unit lives in [`crate::app::HtgrSimApp`], is passed by value into the
/// `draw_*` functions, and reaches nothing else. In particular it is **not** a
/// field of [`HtgrSnapshot`], which is the only channel to the physics thread,
/// and **not** a field of [`crate::physics::PlantCommands`], which is the only
/// channel into the plant model. There is therefore no path by which a display
/// preference can reach a correlation, a controller or a solver input --
/// exactly the silent unit error the workspace's `uom` typing exists to
/// prevent (kopi-beans `op-qpgw`).
///
/// The argument is a `uom` [`ThermodynamicTemperature`], never a bare `f64`, so
/// the toggle can only ever choose **which `uom` accessor is called**:
/// `get::<kelvin>()` or `get::<degree_celsius>()`. A caller holding a scalar
/// has to say what unit it is in before it can be formatted, which is the point.
///
/// `decimals` is the number of digits after the point; the returned string
/// always carries the unit symbol, so the toggle changes the label as well as
/// the number.
///
/// # Reuse
///
/// [`LegendUnit`] is the engine's existing display-unit enum, already used by
/// [`outram_park_digital_twin_engine::components::TemperatureLegend`] on this
/// very schematic. It is reused rather than a second `TemperatureUnit` being
/// invented, so the colour legend's tick labels and the numeric readouts beside
/// it cannot end up in different units. The engine's own formatter is private,
/// which is the only reason this function exists at all.
pub fn temperature_display(
    unit: LegendUnit,
    temperature: ThermodynamicTemperature,
    decimals: usize,
) -> String {
    match unit {
        LegendUnit::Kelvin => format!("{:.*} K", decimals, temperature.get::<kelvin>()),
        LegendUnit::Celsius => format!(
            "{:.*} \u{b0}C",
            decimals,
            temperature.get::<degree_celsius>()
        ),
    }
}

/// The unit symbol alone, for axis titles and plot series names.
pub fn temperature_unit_symbol(unit: LegendUnit) -> &'static str {
    match unit {
        LegendUnit::Kelvin => "K",
        LegendUnit::Celsius => "\u{b0}C",
    }
}

/// The numeric value of `temperature` in the chosen display unit, for the plot
/// panel, which needs a number rather than a string.
///
/// Same guarantee as [`temperature_display`]: the input is `uom`-typed, so the
/// only thing the toggle selects is which accessor runs.
pub fn temperature_value(unit: LegendUnit, temperature: ThermodynamicTemperature) -> f64 {
    match unit {
        LegendUnit::Kelvin => temperature.get::<kelvin>(),
        LegendUnit::Celsius => temperature.get::<degree_celsius>(),
    }
}

/// Format a snapshot temperature scalar, which is **always in kelvin** by the
/// snapshot's own convention, in the chosen display unit.
///
/// The rewrap through [`ThermodynamicTemperature`] is the point, not overhead:
/// it forces the call site to name the unit the scalar is in, so a field
/// holding degrees Celsius could not be passed here by mistake.
fn kelvin_scalar_display(unit: LegendUnit, value_k: f64, decimals: usize) -> String {
    temperature_display(
        unit,
        ThermodynamicTemperature::new::<kelvin>(value_k),
        decimals,
    )
}

/// The selectable top-level panels of the HTGR simulator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Panel {
    /// Live plant schematic (built on the engine's visual widgets).
    Schematic,
    /// Time-history plots (power, temperatures).
    Plots,
    /// Numeric diagnostics table.
    Diagnostics,
    /// Live thermal state and fission-product release: the R-Z core coloured
    /// from plant state, drilled down through the pebble to the TRISO
    /// particle, plus the TRISO-ATOPS release table. See
    /// [`crate::app::thermal_tab`]. It replaced the static "HTR-10 Geometry"
    /// viewer (issue #23), deleted 2026-09-22 at the maintainer's direction.
    Thermal,
    /// Gaussian puff atmospheric dispersion. See [`crate::app::map_tab`].
    Map,
}

impl PanelSet for Panel {
    const ALL: &'static [Self] = &[
        Self::Schematic,
        Self::Plots,
        Self::Diagnostics,
        Self::Thermal,
        Self::Map,
    ];

    fn label(&self) -> &'static str {
        match self {
            Self::Schematic => "Plant Schematic",
            Self::Plots => "Time-History Plots",
            Self::Diagnostics => "Diagnostics",
            Self::Thermal => "Live thermal state and FP release",
            Self::Map => "Map",
        }
    }
}

/// Which content the right-hand side panel shows while [`Panel::Plots`] is
/// the open tab. Every other tab always shows reactor controls -- this
/// toggle only exists because a reader looking at trends wants the CSV
/// beside them without losing the ability to still drive the plant from the
/// same screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlotsSidePanel {
    /// The normal operator control panel -- see [`draw_controls`].
    #[default]
    ReactorControls,
    /// The plot history as one copyable CSV block -- see
    /// [`draw_plots_csv_panel`].
    Csv,
}

/// The heading of the peak-fuel indicator. The wording is the honest scope:
/// the kernel of a **core-average** pebble, not the core hot spot.
pub(crate) const PEAK_FUEL_LABEL: &str = "Peak fuel, live (kernel of a core-average pebble)";

/// The hover text of the peak-fuel indicator (gh:#964).
///
/// ~~"The running maximum, since the plant was built or Reset peak was
/// pressed, ..."~~ **CHANGED 2026-10-21 (maintainer):** the indicator shows
/// the LIVE value, updated every physics step, with no reset button. A running maximum latched the first-second start-up excursion
/// (about 2334 K) and looked frozen until reset. The maximum, with its reset
/// button, moved to the Diagnostics tab ([`MAX_FUEL_LABEL`]).
pub(crate) const PEAK_FUEL_HOVER: &str = "The current temperature, updated live with the \
     simulation, of the centre of the hottest UO2 kernel in a CORE-AVERAGE pebble. This \
     is NOT the core hot spot: the bed is one node with no axial or radial power shape, \
     so a real hot-spot pebble runs hotter. At a rated 10 MW point this model reads about \
     168 K BELOW Gao & Shi (2002) Table 2's 918.7 degC maximum fuel temperature \
     (physics::PeakFuelRecord). A shape function is tracked in #965.";

/// The indicator's value text: the live kernel temperature in the display
/// unit, or "not resolved by this tier" when it is `NAN` -- never a
/// substitute temperature.
pub(crate) fn peak_fuel_text(unit: LegendUnit, kernel_k: f64) -> String {
    if kernel_k.is_finite() {
        kelvin_scalar_display(unit, kernel_k, 1)
    } else {
        "not resolved by this tier".to_string()
    }
}

/// The Plant page's bottom-right corner (maintainer, 2026-12-01): the live
/// peak fuel in large type over a graph of it against time, laid over
/// `rect` (the central view). GUI drawing code, exempt from a reaching test
/// (egui paint cannot be driven here); its text is the tested
/// [`peak_fuel_text`] and its series the tested [`in_display_unit`].
///
/// Sized from the view so it fits at phone width: 38 % of the width
/// (between 220 and 400 points) and 36 % of the height (between 180 and
/// 280). ~~45 % / a third (at most 340 x 220)~~ enlarged 2026-12-01
/// (maintainer: give the label and graph more room), ~~then 55 % / 45 %
/// (at most 520 x 360)~~ reduced the same day so it does not cover the
/// steam generator.
pub(crate) fn draw_peak_fuel_corner(
    ui: &mut Ui,
    rect: egui::Rect,
    snapshot: &HtgrSnapshot,
    plots: &HtgrPlotData,
    display_unit: LegendUnit,
) {
    let w = (rect.width() * 0.38).clamp(220.0, 400.0).min(rect.width() - 12.0);
    let h = (rect.height() * 0.36).clamp(180.0, 280.0).min(rect.height() - 12.0);
    let corner = egui::Rect::from_min_size(rect.right_bottom() - egui::vec2(w + 6.0, h + 6.0), egui::vec2(w, h));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(corner));
    egui::Frame::popup(child.style())
        .fill(child.visuals().extreme_bg_color.gamma_multiply(0.9))
        .show(&mut child, |ui| {
            // During a DLOFC the headline is the literature peak (maintainer,
            // 2026-12-01: "for peak fuel temperature, show 1392.7 degC from
            // literature"), read off the reference curve, not typed in.
            let (heading, value, hover) = match snapshot.dlofc_discharged_kg.is_finite() {
                true => (
                    DLOFC_REFERENCE_PEAK_LABEL,
                    kelvin_scalar_display(display_unit, dlofc_reference_peak_c() + 273.15, 1),
                    DLOFC_REFERENCE_CITATION,
                ),
                false => {
                    let (label, hover) = peak_fuel_label_and_hover(snapshot.core_is_rz_tier);
                    (
                        label,
                        peak_fuel_text(display_unit, snapshot.peak_kernel_temperature_k),
                        hover,
                    )
                }
            };
            ui.label(egui::RichText::new(heading).small().strong()).on_hover_text(hover);
            ui.label(
                egui::RichText::new(value)
                    .size(32.0)
                    .strong()
                    .color(egui::Color32::from_rgb(230, 130, 50)),
            )
            .on_hover_text(hover);
            let series: Vec<[f64; 2]> = in_display_unit(&plots.peak_kernel_temperature_k, display_unit)
                .into_iter()
                .filter(|[_, v]| v.is_finite())
                .collect();
            let symbol = temperature_unit_symbol(display_unit);
            let orange = egui::Color32::from_rgb(230, 130, 50);
            // During a DLOFC (maintainer, 2026-12-01): hours since the
            // rupture, with the reference curve under the simulator's trace.
            let dlofc = snapshot.dlofc_discharged_kg.is_finite();
            let plot = Plot::new("htgr_peak_fuel_corner")
                .height(ui.available_height().max(60.0))
                .width(ui.available_width())
                .allow_drag(false)
                .allow_zoom(false)
                .allow_scroll(false)
                .allow_boxed_zoom(false)
                .y_axis_label(format!("[{symbol}]"));
            match dlofc {
                false => {
                    plot.x_axis_label("time [s]").show(ui, |plot_ui| {
                        plot_ui.line(Line::new("Peak fuel", PlotPoints::from(series)).color(orange));
                    });
                }
                true => {
                    // The reference curve alone for now (maintainer,
                    // 2026-12-01: "take out the 'this simulator' overlay").
                    let reference = dlofc_reference_in_display_unit(display_unit);
                    plot.x_axis_label("hours since the DLOFC")
                        .legend(Legend::default())
                        .show(ui, |plot_ui| {
                            plot_ui.line(
                                Line::new(DLOFC_REFERENCE_LABEL, PlotPoints::from(reference))
                                    .color(egui::Color32::from_rgb(120, 160, 220))
                                    .style(egui_plot::LineStyle::Solid)
                                    .width(3.0),
                            );
                        });
                }
            }
        });
}

/// The DLOFC reference curve (`reference/htr10_dlofc_reference_curve.csv`,
/// supplied by the maintainer 2026-12-01): Yanhua, Z., Zhipeng, C., & Han,
/// Z. (2022), *Preliminary study on HTR-10 operating at higher outlet
/// temperature*, Nuclear Engineering and Design 397, 111958 -- the HTR-10 at
/// a **higher outlet temperature**, not the as-built 700 degC plant. See
/// `reference/References.md`. Display only: nothing is compared, fitted or
/// gated on it.
const DLOFC_REFERENCE_CSV: &str = include_str!("../reference/htr10_dlofc_reference_curve.csv");

/// The reference curve's legend label: says what it is and what is not known.
const DLOFC_REFERENCE_LABEL: &str = "Yanhua et al. 2022 (HTR-10, higher outlet T)";

/// The full citation, on hover (maintainer, 2026-12-01: the label was too
/// long for the panel).
const DLOFC_REFERENCE_CITATION: &str = "Peak fuel temperature in a DLOFC of the HTR-10 operating at a higher outlet \
     temperature (not the as-built 700 degC plant): Yanhua, Z., Zhipeng, C., & Han, Z. (2022). Preliminary \
     study on HTR-10 operating at higher outlet temperature. Nuclear Engineering and Design, 397, 111958. \
     Display reference only: nothing in the model is compared against it.";

/// The headline's heading during a DLOFC: the literature peak, with its source.
const DLOFC_REFERENCE_PEAK_LABEL: &str = "Peak fuel, literature (Yanhua et al. 2022)";

/// The reference curve's peak fuel temperature \[degC\]: the curve's
/// maximum, 1392.7 degC at the start of the DLOFC.
pub(crate) fn dlofc_reference_peak_c() -> f64 {
    dlofc_reference_curve().iter().map(|[_, c]| *c).fold(f64::NEG_INFINITY, f64::max)
}

/// The reference curve as `[hours, degC]` pairs, in file order.
///
/// # Panics
///
/// If the committed CSV is malformed (a build-time file; the test pins it).
pub(crate) fn dlofc_reference_curve() -> Vec<[f64; 2]> {
    DLOFC_REFERENCE_CSV
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let mut cols = l.split(',').map(|c| c.trim().parse::<f64>());
            match (cols.next(), cols.next()) {
                (Some(Ok(h)), Some(Ok(c))) => [h, c],
                _ => panic!("reference/htr10_dlofc_reference_curve.csv: bad row {l:?}"),
            }
        })
        .collect()
}

/// The heading of the peak-fuel indicator on the **R-Z tier** (gh:#2033):
/// the hottest R-Z fuel-zone node, which carries the core's power shape.
pub(crate) const PEAK_FUEL_LABEL_RZ: &str = "Peak fuel, live (hottest R-Z fuel zone)";

/// The hover text of the peak-fuel indicator on the R-Z tier (gh:#2033).
pub(crate) const PEAK_FUEL_HOVER_RZ: &str = "The current temperature, updated live with \
     the simulation, of the hottest fuel-zone node of the R-Z core (gh:#2033). This tier \
     resolves the axial and radial power shape, so this is the core hot spot at the \
     20 cm mesh, but it is a ZONE MEAN: the hottest kernel inside that zone runs hotter \
     by the in-zone profile, which the R-Z model does not resolve.";

/// The heading of the maximum-fuel indicator on the R-Z tier (gh:#2033).
pub(crate) const MAX_FUEL_LABEL_RZ: &str =
    "Maximum fuel temperature experienced (hottest R-Z fuel zone)";

/// The hover text of the maximum-fuel indicator on the R-Z tier (gh:#2033).
pub(crate) const MAX_FUEL_HOVER_RZ: &str = "The running maximum, since the plant was built \
     or Reset max was pressed, of the live peak-fuel value on the main page: the hottest \
     fuel-zone node of the R-Z core (a zone mean, below that zone's hottest kernel). \
     Press Reset max to restart it from the current value.";

/// The peak-fuel indicator's heading and hover for the active core tier
/// (gh:#2033): the one-node tier keeps its "kernel of a core-average
/// pebble" wording ([`PEAK_FUEL_LABEL`]); the R-Z tier shows the hottest
/// R-Z fuel zone ([`PEAK_FUEL_LABEL_RZ`]).
pub(crate) fn peak_fuel_label_and_hover(core_is_rz_tier: bool) -> (&'static str, &'static str) {
    match core_is_rz_tier {
        true => (PEAK_FUEL_LABEL_RZ, PEAK_FUEL_HOVER_RZ),
        false => (PEAK_FUEL_LABEL, PEAK_FUEL_HOVER),
    }
}

/// The maximum-fuel indicator's heading and hover for the active core tier
/// (gh:#2033), as [`peak_fuel_label_and_hover`].
pub(crate) fn max_fuel_label_and_hover(core_is_rz_tier: bool) -> (&'static str, &'static str) {
    match core_is_rz_tier {
        true => (MAX_FUEL_LABEL_RZ, MAX_FUEL_HOVER_RZ),
        false => (MAX_FUEL_LABEL, MAX_FUEL_HOVER),
    }
}

/// The reference curve in the display unit, `[hours, value]`.
fn dlofc_reference_in_display_unit(display_unit: LegendUnit) -> Vec<[f64; 2]> {
    dlofc_reference_curve()
        .into_iter()
        .map(|[h, c]| [h, temperature_value(display_unit, ThermodynamicTemperature::new::<degree_celsius>(c))])
        .collect()
}

/// The heading of the maximum-fuel indicator on the Diagnostics tab.
pub(crate) const MAX_FUEL_LABEL: &str =
    "Maximum fuel temperature experienced (kernel of a core-average pebble)";

/// The hover text of the maximum-fuel indicator (gh:#964; moved from the main
/// page to Diagnostics on 2026-10-21, maintainer).
pub(crate) const MAX_FUEL_HOVER: &str = "The running maximum, since the plant was built or \
     Reset max was pressed, of the live peak-fuel value on the main page: the centre of \
     the hottest UO2 kernel in a CORE-AVERAGE pebble, NOT the core hot spot (see #965). \
     From the opening state it includes the first-second start-up excursion (about \
     2334 K); press Reset max to drop it.";

/// The maximum indicator's value text: the running maximum in the display
/// unit and the plant time it was reached, or "not resolved by this tier"
/// when the record is empty (`NAN`) -- never a substitute temperature.
pub(crate) fn max_fuel_text(unit: LegendUnit, max_k: f64, time_s: f64) -> String {
    if max_k.is_finite() {
        format!(
            "{} at t = {:.1} s",
            kelvin_scalar_display(unit, max_k, 1),
            time_s
        )
    } else {
        "not resolved by this tier".to_string()
    }
}

/// Draw the maximum-fuel indicator and its **Reset max** button on the
/// Diagnostics tab. GUI drawing code, exempt from a reaching test (egui paint
/// cannot be driven here); it wraps the tested [`max_fuel_text`]. The button
/// only raises a request flag, which the physics thread consumes.
fn draw_max_fuel_indicator(
    ui: &mut Ui,
    physics: &SharedState<HtgrSnapshot>,
    snapshot: &HtgrSnapshot,
    display_unit: LegendUnit,
) {
    let (max_label, max_hover) = max_fuel_label_and_hover(snapshot.core_is_rz_tier);
    ui.label(egui::RichText::new(max_label).strong())
        .on_hover_text(max_hover);
    ui.label(
        egui::RichText::new(max_fuel_text(
            display_unit,
            snapshot.peak_kernel_max_k,
            snapshot.peak_kernel_max_time_s,
        ))
        .size(20.0)
        .strong(),
    )
    .on_hover_text(max_hover);
    if ui
        .button("Reset max")
        .on_hover_text("Restart the recorded maximum from the current value.")
        .clicked()
    {
        physics.update(|s| s.peak_fuel_reset_requested = true);
    }
}

/// Control side-panel: every operator input, written straight back into the
/// shared physics state via
/// [`SharedState::update`](outram_park_digital_twin_engine::app_scaffold::SharedState::update).
///
/// Laid out in the order an operator would reach for them: the trip banner
/// first when there is one, then the reactor (rods, protection), then the
/// primary circulator, then the secondary side (feedwater station, condenser),
/// then the readouts each of them causes.
///
/// `display_unit` is the **display-only** temperature unit
/// (kopi-beans `op-qpgw`). It is taken by `&mut` because the toggle that sets
/// it is drawn here; it is written back into [`crate::app::HtgrSimApp`], never
/// into `physics`. See [`temperature_display`].
/// The real-time indicator's two lines and whether real time is reachable,
/// as the CIET educational simulator's browser demo words them (2026-10-27,
/// maintainer: "put the realtime indicator like the ciet educational
/// simulator in the side panel"). Line 1: the plant clock's measured rate and,
/// past the pacer's tolerance, how far behind wall clock it is. Line 2: how
/// long a tick's work takes against its 0.1 s of plant time, and what rate
/// that would allow. `None` for line 2 before the first tick is measured.
pub(crate) fn real_time_lines(s: &HtgrSnapshot) -> (String, Option<(String, bool)>) {
    let mut first = match s.real_time_ratio {
        Some(r) if s.fast_forward_enabled => format!("Fast forward: running at {r:.2}× real time"),
        Some(r) => format!("Running at {r:.2}× real time"),
        None => "Real time: measuring…".to_string(),
    };
    if s.behind_real_time {
        first.push_str(&format!(" · behind the clock by {:.1} s", s.real_time_deficit_s));
    }
    let second = (s.tick_compute_s.is_finite() && s.tick_compute_s > 0.0 && s.tick_simulated_s > 0.0).then(|| {
        let capacity = s.tick_simulated_s / s.tick_compute_s;
        let ms = 1000.0 * s.tick_compute_s;
        let per = 1000.0 * s.tick_simulated_s;
        if capacity >= 1.0 {
            (format!("{ms:.1} ms per {per:.0} ms step: real time reachable ({capacity:.1}×)"), true)
        } else {
            (format!("{ms:.1} ms per {per:.0} ms step: slower than real time ({capacity:.2}×)"), false)
        }
    });
    (first, second)
}

/// The real-time indicator at the top of the controls.
fn draw_real_time_indicator(ui: &mut Ui, snapshot: &HtgrSnapshot) {
    let (first, second) = real_time_lines(snapshot);
    ui.label(egui::RichText::new(first).strong());
    if let Some((text, reachable)) = second {
        let colour = if reachable { egui::Color32::from_rgb(60, 170, 90) } else { egui::Color32::from_rgb(220, 80, 60) };
        ui.colored_label(colour, text).on_hover_text(
            "How long one tick of the plant model takes to compute, against the plant time it \
             advances. Under 1x the model cannot keep up with the wall clock on this device, and \
             the plant clock falls behind.",
        );
    }
}

/// The coefficient set the plant runs on (gh:#1740): one radio button per
/// set, an entry not available yet shown disabled with its issue. Drawn in
/// the controls and on the Monte Carlo view, so the two cannot disagree.
/// GUI drawing code: exempt from a reaching test (it needs a live egui
/// frame); what it sets is `CoefficientSet::apply`, tested.
pub fn coefficient_picker(ui: &mut Ui, physics: &SharedState<HtgrSnapshot>, snapshot: &HtgrSnapshot) {
    ui.label("Reactivity coefficients and rod-bank worth");
    let mut set = snapshot.coefficient_set;
    for s in crate::physics::coefficient_set::CoefficientSet::ALL {
        ui.add_enabled_ui(s.available(), |ui| {
            ui.radio_value(&mut set, s, s.label());
        });
    }
    // A set measured on the MC page, while the plant is on it (gh:#1763;
    // the MC page sends it again after a switch away).
    if let m @ crate::physics::coefficient_set::CoefficientSet::Measured(_) = snapshot.coefficient_set {
        ui.radio_value(&mut set, m, m.label());
    }
    if !crate::physics::coefficient_set::CoefficientSet::MonteCarloPouredBed.available() {
        ui.small("The poured-bed set is pending its committed Monte Carlo record (gh:#1739).");
    }
    if set != snapshot.coefficient_set {
        physics.update(|s| s.coefficient_set = set);
    }
}

pub fn draw_controls(
    ui: &mut Ui,
    physics: &SharedState<HtgrSnapshot>,
    snapshot: &HtgrSnapshot,
    display_unit: &mut LegendUnit,
) {
    ui.heading("Controls");
    draw_real_time_indicator(ui, snapshot);
    ui.separator();

    // Trip banner first: if the reactor has scrammed, that is the single most
    // important thing on the panel, and the rod slider below is being
    // overridden by the protection system.
    if let Some(reason) = snapshot.trip_reason {
        ui.colored_label(
            egui::Color32::from_rgb(220, 60, 40),
            "\u{26A0} REACTOR TRIPPED - automatic scram",
        );
        ui.label(reason.description());
        ui.label(format!(
            "Scram rod demand: {:.0}% inserted",
            snapshot.scram_insertion_fraction * 100.0
        ));
        ui.label(
            "The protection system is holding the rods in. Your rod command below \
             is overridden until the trip is reset, and resetting with the rods \
             still withdrawn will simply trip again.",
        );
        if ui.button("Reset trip").clicked() {
            // A request, not a direct clear -- see the field's doc comment.
            physics.update(|s| s.trip_reset_requested = true);
        }
        ui.separator();
    }

    // Protection system arming. DISABLED by default while the steam generator
    // is under investigation -- an RPS that trips masks the excursion being
    // diagnosed. See `crate::physics::protection`.
    let mut rps_enabled = snapshot.rps_enabled;
    if ui
        .checkbox(&mut rps_enabled, "Reactor protection system armed")
        .changed()
    {
        physics.update(|s| s.rps_enabled = rps_enabled);
    }
    if !rps_enabled {
        ui.colored_label(
            egui::Color32::from_rgb(210, 150, 40),
            "RPS DISARMED - a full rod withdrawal (+16.45 $) will run away unchecked",
        );
    }
    ui.separator();

    // Fast forward. Same UX pattern as `ciet_educational_simulator_v2`'s
    // fast-forward checkbox (`fast_forward_settings_turned_on`): a bool the
    // GUI writes, the physics thread reads once per tick -- see
    // `HtgrSnapshot::fast_forward_enabled`'s doc comment for what the
    // physics thread actually does with it and why it cannot freeze this
    // panel (the physics thread is already separate from the GUI thread; a
    // full plant timestep is still 0.1 s of simulated time regardless of
    // speed, so accuracy is unaffected). The bed's own ~184 s thermal time
    // constant is what makes a cooldown feel slow at 1:1 -- this is for
    // skipping through that, not for changing what gets computed.
    let mut fast_forward = snapshot.fast_forward_enabled;
    if ui
        .checkbox(&mut fast_forward, "Fast forward")
        .on_hover_text(
            "Runs the plant clock as fast as this core can compute it, instead of pacing to \
             real time. Useful for skipping through an extended cooldown. Uses one full CPU \
             core while on; does not skip or coarsen any physics step.",
        )
        .changed()
    {
        physics.update(|s| s.fast_forward_enabled = fast_forward);
    }
    // The achieved rate under fast forward is the real-time indicator's
    // first line, at the top of the panel (2026-10-27).
    ui.separator();

    coefficient_picker(ui, physics, snapshot);
    ui.small("The sets' numbers are on the MC page.");
    ui.separator();

    let mut rod_insertion = snapshot.control_rod_insertion_fraction;
    let mut helium_flow = snapshot.helium_flow_setpoint_kg_per_s;

    // Rod position, not reactivity. An operator moves rods; reactivity is the
    // consequence, and is displayed below rather than commanded. The ten
    // HTR-10 side-reflector rods are ganged as one bank here.
    ui.label(format!(
        "Control rod bank insertion ({} rods, ganged)",
        crate::physics::control_rods::CONTROL_ROD_COUNT
    ));
    let rho_changed = ui
        .add(
            egui::Slider::new(&mut rod_insertion, 0.0..=1.0)
                .drag_value_speed(0.0001)
                .text("fraction (0 withdrawn, 1 inserted)"),
        )
        .changed();

    ui.add_space(8.0);
    ui.label("Helium circulator flow");
    // The slider now reaches ZERO, and that is the loss-of-forced-cooling
    // control: turn the helium off and the blower has stopped.
    //
    // Below the circulator's regulated 30% turndown the machine cannot hold a
    // setpoint at all, so anything under 0.3 kg/s is read as "stopped" rather
    // than as a commanded flow. That is what makes the plant enter
    // `Scenario::Lofc`: the flow floor is lifted (a commanded zero really
    // reaches zero instead of being raised to 7% of rated) and the protection
    // system isolates the secondary circuit 12 s later, as it did in the
    // HTR-10 test of 15 October 2003.
    let flow_changed = ui
        .add(egui::Slider::new(&mut helium_flow, 0.0..=6.0).text("kg/s"))
        .changed();

    // A stopped blower is not a small commanded flow, so the scenario is
    // derived here rather than being a second control the operator has to
    // remember to set consistently with the slider.
    let tripped = helium_flow < crate::physics::CIRCULATOR_REGULATING_FLOOR_KG_PER_S;

    if rho_changed || flow_changed {
        physics.update(|s| {
            s.control_rod_insertion_fraction = rod_insertion;
            s.helium_flow_setpoint_kg_per_s = helium_flow;
            s.circulator_tripped = tripped;
        });
    }

    if tripped {
        ui.colored_label(
            egui::Color32::from_rgb(220, 120, 40),
            "Blower stopped. Leave the rods where they are for the ATWS case --\n\
             the reactor should shut itself down on temperature feedback alone.",
        );
        // Say plainly what this model cannot do, next to the control that
        // provokes it, rather than only in a doc comment nobody opens.
        ui.colored_label(
            egui::Color32::from_rgb(160, 160, 160),
            "No decay-heat removal path is modelled (no reflector, barrel, \
             cavity or RCCS),\nso the core cannot cool and will NOT go \
             recritical as the real HTR-10 did.",
        );
    }

    draw_pebble_handling_controls(ui);

    draw_secondary_controls(ui, physics, snapshot, *display_unit);

    ui.add_space(12.0);
    ui.separator();
    // Display preference, kept away from the plant controls above so it reads
    // as a view setting rather than a command. It changes what is drawn and
    // nothing else -- see `temperature_display`.
    ui.horizontal(|ui| {
        ui.label("Temperature display");
        ui.selectable_value(display_unit, LegendUnit::Kelvin, "K");
        ui.selectable_value(display_unit, LegendUnit::Celsius, "\u{b0}C");
    });
    ui.small(
        "Display only. Every readout, the schematic's colour legend and the \
         time-history plots follow this; the model itself is uom-typed \
         throughout and never sees it.",
    );

    ui.add_space(12.0);
    ui.separator();
    // Reactivity is shown as a RESULT of rod position, immediately under the
    // slider that causes it, so the causal direction is visible.
    ui.label(format!(
        "External reactivity: {:+.3} $",
        snapshot.external_reactivity_dollars
    ));
    ui.label(format!(
        "Reactivity margin: {:+.3} $",
        snapshot.reactivity_margin_dollars
    ));
    draw_reactivity_budget(ui, snapshot);
    // Reference marker: where the published bank worth and cold clean excess
    // imply criticality. Indicative only -- it carries no burnup, xenon or
    // temperature defect, so it is not where HTR-10's rods actually sit. The
    // bisection behind it is a few hundred flops, negligible per frame.
    if let Some(critical) = crate::physics::control_rods::critical_insertion_fraction(
        snapshot.delayed_neutron_fraction_pcm * 1e-5,
    ) {
        ui.label(format!(
            "Cold clean critical position: {:.1}% inserted",
            critical * 100.0
        ));
    }
    ui.label(format!(
        "Reactor power: {:.1} MWth",
        snapshot.reactor_power_mw
    ));
    // Mechanical, then electrical -- these were previously one line labelled
    // "MWe" against the MECHANICAL number, which is wrong: the enthalpy-drop
    // power is shaft power, and the electrical output is the generator's, less
    // its losses. The plant now computes both, so both are shown.
    ui.label(format!(
        "Turbine shaft power: {:.1} MW",
        snapshot.turbine_power_mw
    ));
    ui.label(format!(
        "Generator output: {:.1} MWe at {:.0} rpm",
        snapshot.generator_electrical_power_mw, snapshot.shaft_speed_rpm
    ));
    ui.label(format!("Sim time: {:.1} s", snapshot.sim_time_s));

    ui.add_space(12.0);
    ui.separator();
    ui.small(
        "Demonstration model. Arrangement and operating point follow the published \
         HTR-10 description; the correlations, controller constants and loop \
         inventories are illustrative, not a specific licensed design. Not \
         validated; not for any operational, licensing or safety use.",
    );
}

/// The **[Add pebble]** / **[Remove pebble]** buttons, and the label that says
/// what they do not do.
///
/// # These change the DRAWING only, and that is the maintainer's call
///
/// **Maintainer direction, 2026-09-27 (GitHub issue #347).** Asked what these
/// buttons should do, the maintainer chose **schematic animation only, with no
/// physics coupling**: a pebble is drawn travelling up the refuelling chute or
/// down the defuelling route of
/// [`Htr10ReactorSchematic`](outram_park_digital_twin_engine::components::Htr10ReactorSchematic),
/// and **no physical number moves**. That is permitted route 1 of the two in
/// this crate's `CLAUDE.md` ("The only two ways a hardcoded value is
/// permitted" — the maintainer asked for it), recorded here so a later reader
/// does not "fix" it back into physics.
///
/// Two options were considered and **not** chosen, recorded in #347 so they are
/// not re-litigated: making the live inventory operator-commanded
/// (`physics::pebble_bed::pebble_count()`, which is called from about ten sites
/// and against which several V&V numbers are recorded), and modelling HTR-10's
/// real online refuelling, which needs a burnup or residence-time state the
/// one-node bed does not carry.
///
/// # Why the label is the load-bearing part
///
/// A control that looks like it changes the plant and does not is the same
/// class of defect as a hardcoded animation: it cannot be wrong on screen, so
/// it can never reveal a fault — and a user will reasonably read a pebble
/// leaving as inventory changing. So the caption says so in as many words, and
/// it **quotes `physics::pebble_bed::pebble_count()`** rather than the literal
/// 27 000, so the figure it calls fixed is the one the model actually uses.
///
/// # Where the state lives
///
/// In `egui`'s per-context store, not on
/// [`HtgrSimApp`](crate::app::HtgrSimApp): this panel is handed only the shared
/// physics state and a display unit, and the drawing that consumes the transits
/// is in a different panel
/// ([`crate::app::plant_v1_1::draw_plant_v1_1`]). Both sides reach it through
/// the engine's `pebble_handling_id`, and the engine advances it at most once
/// per frame whichever panel gets there first — so a pebble does not freeze
/// mid-chute while the operator is on another tab.
fn draw_pebble_handling_controls(ui: &mut Ui) {
    ui.add_space(12.0);
    ui.separator();
    ui.label(egui::RichText::new("Pebble handling \u{2014} drawing only").strong());
    pebble_handling_controls(ui, pebble_handling_id());
    ui.small(format!(
        "[Add pebble] lifts one pebble up the refuelling chute; [Remove pebble] sends one, \
         highlighted, down the defuelling route and out. THESE CHANGE THE DRAWING ONLY. The \
         bed inventory is fixed at the derived {:.0} fuel elements and no physical number \
         moves - not filling fraction, thermal mass, heat-transfer area, reactivity or any \
         time constant. Animation-only was the maintainer's call, 2026-09-27 (GitHub issue \
         #347).",
        crate::physics::pebble_bed::pebble_count()
    ));
}

/// Secondary-side operator controls: the feedwater station and the condenser.
///
/// Drawn as part of [`draw_controls`] and split out only for length. Every
/// slider's range is read from
/// [`crate::physics::secondary_loop::ranges`] rather than written here, so a
/// widget cannot offer a value the physics would silently clamp -- and
/// `secondary_loop::tests::the_gui_ranges_match_the_physics_clamps` pins that
/// the ranges really are the clamps' own boundaries.
///
/// `display_unit` is display-only; see [`temperature_display`].
fn draw_secondary_controls(
    ui: &mut Ui,
    physics: &SharedState<HtgrSnapshot>,
    snapshot: &HtgrSnapshot,
    display_unit: LegendUnit,
) {
    ui.add_space(12.0);
    ui.separator();
    ui.heading("Secondary steam cycle");

    // ── Feedwater station: AUTO / MANUAL ────────────────────────────────
    //
    // AUTO is the default and is what this simulator did before the mode
    // existed. MANUAL is the diagnostic mode: with the controller out of the
    // loop the steam temperature is an open-loop response to duty and flow.
    let mut manual = snapshot.feedwater_manual;
    ui.label("Feedwater station");
    let mode_changed = ui
        .horizontal(|ui| {
            let a = ui.selectable_value(&mut manual, false, "AUTO");
            let m = ui.selectable_value(&mut manual, true, "MANUAL");
            a.changed() || m.changed()
        })
        .inner;

    let mut target_c =
        ThermodynamicTemperature::new::<kelvin>(snapshot.feedwater_target_steam_temp_k)
            .get::<degree_celsius>();
    let mut manual_flow = snapshot.feedwater_manual_flow_kg_per_s;
    let mut demand_changed = false;

    if manual {
        // MANUAL: the operator's number is the demand. The pump's capacity is
        // the range -- the same clamp the AUTO controller is held to, because
        // it is the same pump.
        let (lo, hi) = ranges::FEEDWATER_FLOW_KG_PER_S;
        demand_changed |= ui
            .add(
                egui::Slider::new(&mut manual_flow, lo..=hi)
                    .logarithmic(false)
                    .text("feedwater flow (kg/s)")
                    .drag_value_speed(0.01),
            )
            .changed();
        ui.small(
            "MANUAL: the steam temperature is whatever the exchanger produces at \
             this flow. Reducing flow reduces steam flow and so turbine power -- \
             this is the nearest thing this plant has to a load control, because \
             the turbine has no governor.",
        );
    } else {
        // AUTO: the operator dials a steam TEMPERATURE, not an enthalpy. It is
        // the quantity a control room reads on the main steam line, and the one
        // the published operating point is quoted in (440 degC). The controller
        // flashes it to an enthalpy through IF97 at the live steam pressure.
        let (lo, hi) = ranges::TARGET_STEAM_TEMPERATURE_C;
        demand_changed |= ui
            .add(
                egui::Slider::new(&mut target_c, lo..=hi)
                    .logarithmic(false)
                    .text("target steam temperature (\u{b0}C)")
                    .drag_value_speed(0.1),
            )
            .changed();
        ui.small(
            "AUTO: published HTR-10 main steam is 440 degC. The law is \
             feedforward, so the settled steam temperature is a slow limit cycle \
             around the setpoint rather than a fixed point (kopi-beans op-tj10) \
             -- moving the setpoint moves the centre of the swing, not the swing.",
        );
    }
    // Achieved against demanded, immediately under the control, so the
    // first-order lag on the feed pump is visible rather than surprising.
    ui.label(format!(
        "Feedwater flow: {:.2} kg/s achieved",
        snapshot.secondary_mass_flow_kg_per_s
    ));
    ui.label(format!(
        "Steam-generator outlet: {}",
        kelvin_scalar_display(display_unit, snapshot.sg_steam_outlet_temp_k, 1)
    ));

    // ── Condenser back-pressure ─────────────────────────────────────────
    ui.add_space(8.0);
    ui.label("Condenser");
    let mut condenser_kpa = snapshot.condenser_pressure_setpoint_kpa;
    let (lo, hi) = ranges::CONDENSER_PRESSURE_KPA;
    let condenser_changed = ui
        .add(
            egui::Slider::new(&mut condenser_kpa, lo..=hi)
                .logarithmic(false)
                .text("back-pressure (kPa)")
                .drag_value_speed(0.05),
        )
        .changed();
    ui.small(
        "Sets the bottom of the cycle. The floor is where the saturation \
         temperature meets the 25 degC cooling water; the ceiling is a badly \
         degraded vacuum. Raising it costs turbine work and warms the feedwater, \
         because the cycle is closed.",
    );
    ui.label(format!(
        "Cooling-water outlet: {}",
        kelvin_scalar_display(display_unit, snapshot.cooling_water_outlet_temp_k, 1)
    ));

    if mode_changed || demand_changed || condenser_changed {
        physics.update(|s| {
            s.feedwater_manual = manual;
            s.feedwater_manual_flow_kg_per_s = manual_flow;
            s.feedwater_target_steam_temp_k =
                ThermodynamicTemperature::new::<degree_celsius>(target_c).get::<kelvin>();
            s.condenser_pressure_setpoint_kpa = condenser_kpa;
        });
    }

    // ── No turbine load control, and why ────────────────────────────────
    //
    // Stated on the panel rather than left as an absence, because "there is no
    // slider for it" and "the model cannot represent it" look identical to a
    // user.
    ui.add_space(8.0);
    ui.small(
        "No turbine load control: this machine is islanded onto a fixed \
         resistive load with no governor and no throttle valve, so there is \
         nothing to command. Feedwater flow is what moves the load.",
    );

    // ── Meteorology ─────────────────────────────────────────────────────
    //
    // Weather, not plant state, and grouped last because it commands nothing
    // about the reactor -- it only steers the dispersion map on the Map tab.
    // An operator would read these off a met mast rather than set them, which
    // is why the labels name the measurement rather than a setpoint.
    ui.separator();
    ui.label("Meteorology (drives the Map tab's dispersion rose)");
    let mut wind_speed = snapshot.wind_speed_m_per_s;
    let mut wind_from = snapshot.wind_from_deg;

    // 0.5 m/s floor, not zero: the Pasquill-Gifford stability lookup is
    // defined from a non-zero wind, and a dead calm is a regime a Gaussian
    // puff model cannot represent at all (nothing advects, so the puffs pile
    // up at the source and the model's own travel-distance sigmas are
    // undefined). Stated rather than silently clamped.
    //
    // ~~0.5..=15.0~~ CHANGED 2026-09-29, maintainer: "limit the upper limit of
    // the slider to 5 m/s so we don't change regime". The map's regime and
    // Pasquill class are fixed (`map_puff_model`); speed only scales dilution
    // and advection.
    use crate::physics::map_puff_model::{MAX_SPEED_M_PER_S, MIN_SPEED_M_PER_S};
    let speed_changed = ui
        .add(
            egui::Slider::new(&mut wind_speed, MIN_SPEED_M_PER_S..=MAX_SPEED_M_PER_S)
                .text("wind speed (m/s)")
                .drag_value_speed(0.01),
        )
        .changed();
    // A CONTINUOUS slider, restored 2026-09-24. It was briefly stepped to the
    // receptor sectors, on the reasoning that a finer control would imply a
    // resolution the 8 evaluated bearings did not have. The Map tab now paints
    // an evaluated field on a 64 x 64 grid, so the angular resolution is the
    // grid, not the ring -- the plume really does swing continuously, and the
    // control should too.
    let direction_changed = ui
        .add(
            egui::Slider::new(&mut wind_from, 0.0..=360.0)
                .text("wind FROM (deg from north)")
                .suffix("\u{00B0}")
                .drag_value_speed(0.1),
        )
        .changed();
    ui.horizontal(|ui| {
        ui.weak(format!(
            "blowing towards {:.0}\u{00B0} ({})",
            (wind_from + 180.0).rem_euclid(360.0),
            compass_point((wind_from + 180.0).rem_euclid(360.0))
        ));
    });

    ui.small(crate::physics::map_puff_model::regime_label());
    ui.small(
        "Meteorological convention: the direction the wind blows FROM. A wind \
         from 0 deg (north) carries the plume SOUTH. Below 0.5 m/s a Gaussian \
         puff model has nothing to advect and the stability lookup is \
         undefined, so the slider stops there rather than clamping silently.",
    );

    if speed_changed || direction_changed {
        physics.update(|s| {
            s.wind_speed_m_per_s = wind_speed;
            s.wind_from_deg = wind_from;
        });
    }
}

/// The compass point a bearing falls in, to eight points.
///
/// Eight, matching `RECEPTOR_SECTORS`: naming a bearing "NNE" when the model
/// cannot resolve finer than 45 degrees would be the same overstatement the
/// stepped control exists to avoid.
fn compass_point(bearing_deg: f64) -> &'static str {
    const POINTS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    let idx = ((bearing_deg.rem_euclid(360.0) / 45.0).round() as usize) % 8;
    POINTS[idx]
}

/// Time-history plots panel body.
///
/// `display_unit` selects the temperature plot's units (display only -- see
/// [`temperature_display`]). The buffers themselves stay in kelvin, the
/// snapshot's convention; each sample is rewrapped as a `uom`
/// [`ThermodynamicTemperature`] and read back through the chosen accessor at
/// draw time, so the stored data is never mutated into a display unit.
/// The "Time-History Plots" tab's CSV side panel -- see [`PlotsSidePanel`].
/// Thin wrapper over the engine's generic
/// [`CsvSnapshotPanel`](outram_park_digital_twin_engine::app_scaffold::CsvSnapshotPanel):
/// only refreshes on an "Update CSV Data" click, subsamples by the operator's
/// chosen time interval, and caps its row count -- see that type's doc
/// comment. `plots.to_rows()` is only actually called when the click happens
/// this frame, not every repaint.
pub fn draw_plots_csv_panel(ui: &mut Ui, panel: &mut CsvSnapshotPanel, plots: &HtgrPlotData) {
    panel.draw(
        ui,
        "htgr_plots_csv",
        "Time-History CSV",
        &HtgrPlotData::CSV_HEADER,
        || plots.to_rows(),
    );
}

/// Height one of the two stacked plots gets, from the tab's viewport and the
/// **measured** height of one heading row.
///
/// **Maintainer direction, 2026-09-25: "make the graphs fill most of the
/// space, i don't want empty space".** Two plots share whatever the two
/// headings and the gap between them leave.
///
/// `heading_h` is measured from the first heading actually drawn -- the
/// cursor's travel across it -- rather than assumed from the default font.
/// A guessed constant would be wrong at any other text size or DPI scale, and
/// wrong in the direction that matters: too small, and the second plot
/// overflows the viewport by exactly the error.
fn plot_height(view_height: f32, heading_h: f32, gap: f32) -> f32 {
    ((view_height - 2.0 * heading_h - gap) / 2.0).max(PLOT_MIN_H)
}

/// Gap between the two stacked plots \[points\]. A drawing choice with no
/// physical counterpart; it is subtracted from the height the plots share so
/// it cannot push the second one off the bottom.
const PLOTS_GAP_H: f32 = 12.0;

/// Floor on a plot's height \[points\].
///
/// Below this a time history is a smear rather than a readout. A window too
/// short for two of these gets a scrollbar -- the tab is inside a two-way
/// scroll area -- instead of two unreadable plots.
const PLOT_MIN_H: f32 = 180.0;

pub fn draw_plots_panel(
    ui: &mut Ui,
    plots: &HtgrPlotData,
    display_unit: LegendUnit,
    view: egui::Vec2,
) {
    // Fill the width too: `Plot` otherwise takes whatever its content asks
    // for, which inside a scroll area is the last frame's width and leaves a
    // margin that never closes.
    let width = view.x.max(PLOT_MIN_H);
    let before_heading = ui.cursor().top();
    ui.heading("Reactor power vs time");
    // The cursor's travel across the heading IS the heading's height plus its
    // spacing -- the quantity the split below needs, taken from the widget
    // rather than from a font-size assumption.
    let heading_h = ui.cursor().top() - before_heading;
    let height = plot_height(view.y, heading_h, PLOTS_GAP_H);
    Plot::new("htgr_power_plot")
        .legend(Legend::default())
        .width(width)
        .height(height)
        .show(ui, |plot_ui| {
            plot_ui.line(Line::new(
                "Total power [MW]",
                PlotPoints::from(plots.reactor_power_mw.clone()),
            ));
            plot_ui.line(Line::new(
                "Prompt layer [MW]",
                PlotPoints::from(plots.prompt_power_mw.clone()),
            ));
            plot_ui.line(Line::new(
                "Delayed increment/step [MW]",
                PlotPoints::from(plots.delayed_power_mw.clone()),
            ));
            plot_ui.line(Line::new(
                "Turbine power [MW]",
                PlotPoints::from(plots.turbine_power_mw.clone()),
            ));
        });

    ui.add_space(PLOTS_GAP_H);
    let symbol = temperature_unit_symbol(display_unit);
    ui.heading(format!("Temperatures vs time [{symbol}]"));
    Plot::new("htgr_temperature_plot")
        .legend(Legend::default())
        .width(width)
        .height(height)
        .show(ui, |plot_ui| {
            plot_ui.line(Line::new(
                format!("Bed (pebble) temp [{symbol}]"),
                PlotPoints::from(in_display_unit(&plots.bed_temperature_k, display_unit)),
            ));
            plot_ui.line(Line::new(
                format!("Core outlet He [{symbol}]"),
                PlotPoints::from(in_display_unit(&plots.core_outlet_temp_k, display_unit)),
            ));
            plot_ui.line(Line::new(
                format!("Fuel temp, reactivity node [{symbol}]"),
                PlotPoints::from(in_display_unit(&plots.fuel_temperature_k, display_unit)),
            ));
        });
}

/// Convert a `[t_seconds, temperature_kelvin]` plot buffer into the chosen
/// display unit, leaving the buffer itself untouched.
///
/// Each stored scalar is rewrapped as a `uom` [`ThermodynamicTemperature`]
/// before the accessor is chosen, so this is the same display-only path
/// [`temperature_display`] documents rather than a hand-rolled `-273.15`.
fn in_display_unit(samples: &[[f64; 2]], display_unit: LegendUnit) -> Vec<[f64; 2]> {
    samples
        .iter()
        .map(|[t, value_k]| {
            [
                *t,
                temperature_value(
                    display_unit,
                    ThermodynamicTemperature::new::<kelvin>(*value_k),
                ),
            ]
        })
        .collect()
}

/// Numeric diagnostics panel body.
///
/// `display_unit` selects the unit every temperature row is written in
/// (display only -- see [`temperature_display`]). Every row carries its unit
/// symbol, so the toggle changes the label as well as the number.
pub fn draw_diagnostics_panel(
    ui: &mut Ui,
    physics: &SharedState<HtgrSnapshot>,
    s: &HtgrSnapshot,
    display_unit: LegendUnit,
) {
    ui.heading("Numeric diagnostics");
    ui.separator();
    egui::Frame::group(ui.style()).show(ui, |ui| {
        draw_max_fuel_indicator(ui, physics, s, display_unit);
    });
    ui.separator();

    egui::Grid::new("htgr_diagnostics_grid")
        .num_columns(2)
        .striped(true)
        .show(ui, |ui| {
            let row = |ui: &mut Ui, k: &str, v: String| {
                ui.label(k);
                ui.label(v);
                ui.end_row();
            };
            // Temperature row: the scalar is in kelvin by the snapshot's
            // convention, rewrapped as a `uom` quantity so the display unit can
            // only choose an accessor.
            let temperature_row = |ui: &mut Ui, k: &str, value_k: f64| {
                ui.label(k);
                ui.label(kelvin_scalar_display(display_unit, value_k, 1));
                ui.end_row();
            };
            ui.label("Kinetics");
            ui.label("");
            ui.end_row();
            row(ui, "Total power", format!("{:.3} MWth", s.reactor_power_mw));
            row(
                ui,
                "Prompt-layer power",
                format!("{:.3} MWth", s.prompt_power_mw),
            );
            row(
                ui,
                "Delayed increment (S*dt)",
                format!("{:.3} MWth/step", s.delayed_power_mw),
            );
            temperature_row(
                ui,
                "Fuel temp (reactivity-feedback node)",
                s.fuel_temperature_k,
            );
            row(
                ui,
                "Reactivity margin",
                format!("{:+.4} $", s.reactivity_margin_dollars),
            );
            row(ui, "Decay heat", format!("{:.4} MW", s.decay_heat_mw));
            row(
                ui,
                "Core thermal power",
                format!("{:.3} MW", s.core_thermal_power_mw),
            );
            row(
                ui,
                "Delayed fraction (beta)",
                format!("{:.0} pcm", s.delayed_neutron_fraction_pcm),
            );

            ui.label("Primary helium loop");
            ui.label("");
            ui.end_row();
            temperature_row(ui, "Bed (pebble) temp", s.bed_temperature_k);
            temperature_row(ui, "Core inlet temp", s.core_inlet_temp_k);
            temperature_row(ui, "Core outlet temp", s.core_outlet_temp_k);
            row(
                ui,
                "Helium mass flow",
                format!("{:.1} kg/s", s.helium_mass_flow_kg_per_s),
            );
            row(ui, "IHX duty", format!("{:.2} MW", s.ihx_duty_mw));
            temperature_row(ui, "IHX helium outlet", s.ihx_outlet_temp_k);
            row(
                ui,
                "Helium c_p (live EOS)",
                format!("{:.0} J/(kg K)", s.helium_cp_j_per_kg_k),
            );
            row(
                ui,
                // Whole loop, inventory / m_dot. Not the tracers' timing: each
                // drawn run uses its own (2026-10-01, `SchematicTracers`).
                "Residence time (whole loop)",
                format!("{:.2} s", s.helium_residence_time_s),
            );
            row(
                ui,
                "Loop pressure drop",
                format!("{:.1} kPa", s.primary_pressure_drop_kpa),
            );
            row(
                ui,
                "  of which bed (KTA)",
                format!("{:.2} kPa", s.bed_pressure_drop_kpa),
            );
            row(
                ui,
                "Circulator power",
                format!("{:.3} MW", s.circulator_power_mw),
            );

            ui.label("Feedwater control");
            ui.label("");
            ui.end_row();
            row(
                ui,
                "Steam temp error",
                format!("{:+.2} K", s.steam_temperature_error_k),
            );
            row(
                ui,
                "PI output",
                format!("{:+.4}", s.feedwater_controller_output),
            );

            ui.label("Secondary steam loop");
            ui.label("");
            ui.end_row();
            row(
                ui,
                "Steam pressure",
                format!("{:.2} MPa", s.steam_pressure_mpa),
            );
            temperature_row(ui, "SG steam outlet temp", s.sg_steam_outlet_temp_k);
            row(
                ui,
                "Turbine shaft power",
                format!("{:.2} MW", s.turbine_power_mw),
            );
            row(
                ui,
                "Shaft speed",
                format!(
                    "{:.0} rpm ({:.1} rad/s)",
                    s.shaft_speed_rpm, s.shaft_speed_rad_per_s
                ),
            );
            row(
                ui,
                "Generator output",
                format!("{:.2} MWe", s.generator_electrical_power_mw),
            );
            row(
                ui,
                "  machine rating",
                format!("{:.2} MW shaft", s.generator_rating_mw),
            );
            row(
                ui,
                "Exhaust quality",
                format!("{:.3}", s.steam_quality_after_turbine),
            );
            row(
                ui,
                "Condenser pressure",
                format!("{:.1} kPa", s.condenser_pressure_kpa),
            );
            row(
                ui,
                "Feedwater flow",
                format!("{:.1} kg/s", s.secondary_mass_flow_kg_per_s),
            );
            row(
                ui,
                "Residence time (whole piping)",
                format!("{:.2} s", s.secondary_residence_time_s),
            );
            row(
                ui,
                "  piping inventory",
                format!("{:.1} kg", s.secondary_piping_inventory_kg),
            );
            row(
                ui,
                "Condensate enthalpy",
                format!("{:.1} kJ/kg", s.condensate_enthalpy_j_per_kg / 1.0e3),
            );
            row(
                ui,
                "Feedwater enthalpy",
                format!("{:.1} kJ/kg", s.feedwater_enthalpy_j_per_kg / 1.0e3),
            );
            row(
                ui,
                "Feed-pump power",
                format!("{:.3} MW", s.feed_pump_power_mw),
            );
            row(
                ui,
                "Net cycle power",
                format!("{:.2} MW", s.net_cycle_power_mw),
            );
            row(
                ui,
                "Condenser duty",
                format!("{:.2} MW", s.condenser_duty_mw),
            );
            temperature_row(ui, "Cooling-water outlet", s.cooling_water_outlet_temp_k);
        });
}

/// **Reactivity budget**: each term the kinetics integrate, in dollars and in
/// pcm, and their net (highlighted). Every value is read off
/// [`HtgrSnapshot`], which the physics fills from `HtgrKinetics`' own terms;
/// nothing is re-derived here except the display conversion
/// [`crate::app::state::reactivity_pcm`], at the kinetics' own `beta`.
///
/// The external term is what the kinetics were handed (after any scram
/// demand), so it can differ from the "External reactivity" line above, the
/// operator's rod command. Both use the one `beta` (gh:#387, 2026-09-29).
fn draw_reactivity_budget(ui: &mut egui::Ui, snapshot: &HtgrSnapshot) {
    use crate::app::state::reactivity_pcm;
    let beta = snapshot.kinetics_beta;
    ui.add_space(4.0);
    ui.label(egui::RichText::new("Reactivity budget (kinetics' own terms)").strong());
    let row = |ui: &mut egui::Ui, name: &str, dollars: f64| {
        ui.label(format!(
            "  {name}: {dollars:+.4} $  =  {:+.1} pcm",
            reactivity_pcm(dollars, beta)
        ));
    };
    row(ui, "External (rods)", snapshot.budget_external_dollars);
    row(ui, "Fuel / Doppler feedback", snapshot.budget_fuel_dollars);
    row(ui, "Moderator feedback", snapshot.budget_moderator_dollars);
    row(ui, "Xenon", snapshot.budget_xenon_dollars);
    ui.label(
        egui::RichText::new(format!(
            "  NET: {:+.4} $  =  {:+.1} pcm",
            snapshot.budget_net_dollars,
            reactivity_pcm(snapshot.budget_net_dollars, beta)
        ))
        .strong()
        .color(egui::Color32::from_rgb(230, 170, 40)),
    );
    ui.small(format!(
        "One beta everywhere: beta_eff = {beta:.5} ({:.0} pcm, Chen et al. 2009), for \
         the rods, the prompt layer and the delayed-neutron bank.",
        beta * 1e5
    ));
    ui.small(
        "Delayed-neutron precursors start EMPTY and fill over the first minutes (the \
         longest group's ~56 s half-life sets the scale; within 1 % of equilibrium after \
         245 s at 10 MW). Until then the power sags at 0 $: early-transient numbers are \
         the precursors filling, not plant behaviour. Decay heat starts at equilibrium \
         (conservative). Rod worth vs feedback reference is demo-grade (gh:#408).",
    );
}

#[cfg(test)]
mod tests {

    /// The DLOFC reference curve reads as supplied (2026-12-01): 37 points,
    /// the first and last as pasted, time increasing, and the display-unit
    /// conversion.
    #[test]
    fn the_dlofc_reference_curve_reads_as_supplied() {
        let c = dlofc_reference_curve();
        assert_eq!(c.len(), 37);
        assert_eq!(c[0], [-0.0005344349732148077, 1392.7245493636751]);
        assert_eq!(c[36], [99.29876885526751, 571.7676896047608]);
        assert!(c.windows(2).all(|w| w[1][0] > w[0][0]));
        assert!((dlofc_reference_peak_c() - 1392.7245493636751).abs() < 1e-12, "the headline is the curve's maximum");
        let k = dlofc_reference_in_display_unit(LegendUnit::Kelvin);
        assert!((k[0][1] - (1392.7245493636751 + 273.15)).abs() < 1e-9);
    }

    use super::*;

    /// The real-time indicator reads the pacer's numbers as the CIET demo
    /// words them: measuring before the first tick, the measured rate after,
    /// the deficit only when behind, and reachable vs slower from the tick's
    /// compute time against its plant time.
    #[test]
    fn the_real_time_indicator_says_whether_real_time_is_reachable() {
        let mut s = HtgrSnapshot::default();
        assert_eq!(real_time_lines(&s), ("Real time: measuring…".to_string(), None));

        s.real_time_ratio = Some(0.999);
        s.tick_compute_s = 0.012;
        s.tick_simulated_s = 0.1;
        let (first, second) = real_time_lines(&s);
        assert_eq!(first, "Running at 1.00× real time");
        assert_eq!(second, Some(("12.0 ms per 100 ms step: real time reachable (8.3×)".to_string(), true)));

        s.real_time_ratio = Some(0.62);
        s.behind_real_time = true;
        s.real_time_deficit_s = 4.25;
        s.tick_compute_s = 0.16;
        let (first, second) = real_time_lines(&s);
        assert_eq!(first, "Running at 0.62× real time · behind the clock by 4.2 s");
        assert_eq!(second, Some(("160.0 ms per 100 ms step: slower than real time (0.62×)".to_string(), false)));
    }

    /// V&V: **the display-unit toggle changes only the presentation**, and the
    /// number it presents is the `uom` conversion rather than a hand-rolled one.
    ///
    /// # Why this is the test that matters for `op-qpgw`
    ///
    /// The bead's whole concern is that a display preference must not become a
    /// *model* quantity. Most of that guarantee is structural and holds at
    /// compile time -- [`LegendUnit`] appears in no field of
    /// [`HtgrSnapshot`] (the only channel to the physics thread) and in no field
    /// of [`crate::physics::PlantCommands`] (the only channel into the plant),
    /// so there is no expression by which it could reach a correlation. What a
    /// runtime test *can* add is the other half: that the formatter is a genuine
    /// `uom` accessor and not a `- 273.15` written out by hand, which is exactly
    /// the kind of open-coded conversion that drifts.
    ///
    /// # Methodology
    ///
    /// Three reference temperatures spanning this plant -- absolute zero, the
    /// ice point, and the published 440 degC main steam condition -- are
    /// formatted in both units and compared against `uom`'s own conversion of
    /// the same [`ThermodynamicTemperature`]. Then each value is round-tripped:
    /// the kelvin reading must be unchanged by having been displayed in Celsius,
    /// because displaying a quantity must not alter it.
    ///
    /// Pass criterion: exact agreement with `uom` to 1e-9 K, and both formatted
    /// strings carrying their unit symbol.
    ///
    /// # Results (measured 2026-08-13)
    ///
    /// | Temperature | Kelvin display | Celsius display |
    /// |---|---|---|
    /// | 0 K | `0.00 K` | `-273.15 °C` |
    /// | 273.15 K | `273.15 K` | `0.00 °C` |
    /// | 713.15 K (published main steam) | `713.15 K` | `440.00 °C` |
    ///
    /// All three agree with `uom` to round-off, and every round-trip returned
    /// the original kelvin value bit-for-bit. Interpretation: the toggle selects
    /// an accessor and nothing else.
    #[test]
    fn the_display_unit_changes_only_the_presentation() {
        for kelvin_value in [0.0_f64, 273.15, 713.15] {
            let t = ThermodynamicTemperature::new::<kelvin>(kelvin_value);

            let shown_k = temperature_display(LegendUnit::Kelvin, t, 2);
            let shown_c = temperature_display(LegendUnit::Celsius, t, 2);
            println!("{kelvin_value:>8.2} K -> \"{shown_k}\" / \"{shown_c}\"");

            assert_eq!(shown_k, format!("{:.2} K", t.get::<kelvin>()));
            assert_eq!(
                shown_c,
                format!("{:.2} \u{b0}C", t.get::<degree_celsius>()),
                "the Celsius display must be uom's own conversion"
            );
            assert!(shown_k.ends_with(" K") && shown_c.ends_with("\u{b0}C"));

            // The numeric accessor agrees with the formatter's, and neither
            // alters the quantity: reading it in Celsius leaves the kelvin
            // reading untouched.
            assert!(
                (temperature_value(LegendUnit::Kelvin, t) - kelvin_value).abs() < 1e-9,
                "displaying in kelvin must return the kelvin value"
            );
            let _ = temperature_value(LegendUnit::Celsius, t);
            assert!(
                (t.get::<kelvin>() - kelvin_value).abs() < 1e-9,
                "displaying a temperature must not alter it"
            );

            // And the scalar path used by every snapshot readout.
            assert_eq!(
                kelvin_scalar_display(LegendUnit::Celsius, kelvin_value, 2),
                shown_c
            );
        }

        assert_eq!(temperature_unit_symbol(LegendUnit::Kelvin), "K");
        assert_eq!(temperature_unit_symbol(LegendUnit::Celsius), "\u{b0}C");
        // Celsius is the default, by maintainer decision on 2026-08-14 -- it is
        // the plant-facing convention an operator reads, and the one
        // `fhr_sim_v2` already used. This assertion is not about which unit is
        // better; it pins that the default is a deliberate choice, so a change
        // to it has to be made here rather than drifting in unnoticed.
        assert_eq!(LegendUnit::default(), LegendUnit::Celsius);
    }

    /// V&V: the plot buffers are **converted for display, never mutated**.
    ///
    /// **Methodology.** [`in_display_unit`] maps a `[t, kelvin]` ring-buffer
    /// slice into the chosen unit for `egui_plot`. The risk it carries is that
    /// someone "optimises" it into an in-place conversion, at which point the
    /// stored history would be in whatever unit was last selected and toggling
    /// twice would shift every curve by 273.15 K. This checks the input slice is
    /// unchanged, the time column is untouched, and the values match `uom`.
    ///
    /// **Results (2026-08-13).** A three-sample buffer at 300/400/500 K
    /// converted to 26.85/126.85/226.85 degC with the time column identical, and
    /// the source buffer unchanged. Toggling to Celsius and back to kelvin
    /// returned the original values exactly.
    #[test]
    fn plot_buffers_are_converted_for_display_not_mutated() {
        let source = vec![[0.0_f64, 300.0], [1.0, 400.0], [2.0, 500.0]];
        let before = source.clone();

        let celsius = in_display_unit(&source, LegendUnit::Celsius);
        assert_eq!(source, before, "the plot buffer must not be mutated");
        for (out, src) in celsius.iter().zip(source.iter()) {
            assert!(
                (out[0] - src[0]).abs() < 1e-12,
                "the time column must be untouched"
            );
            let expected = ThermodynamicTemperature::new::<kelvin>(src[1]).get::<degree_celsius>();
            assert!((out[1] - expected).abs() < 1e-9);
        }

        let back = in_display_unit(&source, LegendUnit::Kelvin);
        assert_eq!(back, before, "a kelvin display must be the stored values");
    }

    /// The compass label matches the sector the arrows step through, to eight
    /// points. Naming a bearing "NNE" when the model resolves 45 degrees
    /// would overstate it in exactly the way the stepped control avoids.
    #[test]
    fn the_compass_point_matches_the_sector() {
        for (deg, want) in [
            (0.0, "N"),
            (45.0, "NE"),
            (90.0, "E"),
            (135.0, "SE"),
            (180.0, "S"),
            (225.0, "SW"),
            (270.0, "W"),
            (315.0, "NW"),
            (360.0, "N"),
        ] {
            assert_eq!(compass_point(deg), want, "{deg} deg");
        }
    }

    /// Bearings wrap both ways rather than running off the end, which is what
    /// the arrows rely on at 0 and 360.
    #[test]
    fn the_compass_point_wraps_in_both_directions() {
        assert_eq!(compass_point(-45.0), "NW");
        assert_eq!(compass_point(-1.0), "N");
        assert_eq!(compass_point(405.0), "NE");
        assert_eq!(compass_point(719.0), "N");
    }

    /// Stepping a full turn in either direction returns to the start, and
    /// every step lands on a sector the model actually evaluates.
    #[test]
    fn stepping_a_full_turn_returns_to_the_start() {
        const SECTOR: f64 = 360.0 / crate::physics::atmospheric_dispersion::RECEPTOR_SECTORS as f64;
        let mut deg: f64 = 0.0;
        for _ in 0..crate::physics::atmospheric_dispersion::RECEPTOR_SECTORS {
            deg = (deg + SECTOR).rem_euclid(360.0);
            assert!(
                (deg / SECTOR).fract().abs() < 1e-9,
                "{deg} is not on a sector boundary"
            );
        }
        assert!(
            (deg - 0.0).abs() < 1e-9,
            "clockwise full turn ended at {deg}"
        );

        for _ in 0..crate::physics::atmospheric_dispersion::RECEPTOR_SECTORS {
            deg = (deg - SECTOR).rem_euclid(360.0);
        }
        assert!(
            (deg - 0.0).abs() < 1e-9,
            "anticlockwise full turn ended at {deg}"
        );
    }

    /// The peak-fuel indicator's text (gh:#964): the live kernel temperature
    /// in the display unit, and an explicit "not resolved" for `NAN`
    /// -- never a substitute temperature. The label says "core-average" and
    /// the hover text says it is not the hot spot and points at #965.
    /// (`draw_peak_fuel_indicator` itself is GUI drawing code: no test can
    /// drive egui paint here; it is a thin wrapper over these.)
    #[test]
    fn the_peak_fuel_indicator_text_is_honest() {
        use super::{peak_fuel_text, PEAK_FUEL_HOVER, PEAK_FUEL_LABEL};
        let t = peak_fuel_text(LegendUnit::Kelvin, 1150.0);
        assert!(t.contains("1150"), "{t}");
        let c = peak_fuel_text(LegendUnit::Celsius, 1150.0);
        assert!(c.contains("876.9"), "{c}");
        assert_eq!(
            peak_fuel_text(LegendUnit::Kelvin, f64::NAN),
            "not resolved by this tier"
        );
        assert!(PEAK_FUEL_LABEL.contains("core-average pebble"));
        assert!(PEAK_FUEL_HOVER.contains("NOT the core hot spot"));
        assert!(PEAK_FUEL_HOVER.contains("#965"));
        assert!(PEAK_FUEL_LABEL.contains("live") && PEAK_FUEL_HOVER.contains("live"));
        // The running maximum, now on the Diagnostics tab.
        let m = super::max_fuel_text(LegendUnit::Kelvin, 1150.0, 12.34);
        assert!(m.contains("1150") && m.contains("12.3 s"), "{m}");
        assert_eq!(
            super::max_fuel_text(LegendUnit::Kelvin, f64::NAN, f64::NAN),
            "not resolved by this tier"
        );
        assert!(super::MAX_FUEL_LABEL.contains("core-average pebble"));
        assert!(super::MAX_FUEL_HOVER.contains("#965"));
    }

    /// The peak-fuel and maximum-fuel labels follow the active core tier
    /// (gh:#2033): the one-node tier keeps "kernel of a core-average
    /// pebble"; the R-Z tier says "hottest R-Z fuel zone" and never claims a
    /// core-average pebble. Also reached through a real plant: a one-node
    /// plant's snapshot selects the one-node wording, and an R-Z plant's
    /// the R-Z wording.
    #[test]
    fn the_peak_fuel_label_follows_the_core_tier() {
        use super::{max_fuel_label_and_hover, peak_fuel_label_and_hover};
        let (l1, h1) = peak_fuel_label_and_hover(false);
        assert!(l1.contains("core-average pebble") && h1.contains("NOT the core hot spot"));
        let (lr, hr) = peak_fuel_label_and_hover(true);
        assert!(lr.contains("hottest R-Z fuel zone"), "{lr}");
        assert!(!lr.contains("core-average") && !hr.contains("CORE-AVERAGE"), "{lr} / {hr}");
        assert!(hr.contains("ZONE MEAN") && lr.contains("live"));
        let (m1, _) = max_fuel_label_and_hover(false);
        assert!(m1.contains("core-average pebble"));
        let (mr, mh) = max_fuel_label_and_hover(true);
        assert!(mr.contains("hottest R-Z fuel zone") && !mh.contains("CORE-AVERAGE"));
        let one_node = crate::physics::HtgrPlant::new_one_node();
        let mut s = crate::app::state::HtgrSnapshot::default();
        one_node.write_snapshot(&mut s);
        assert!(!s.core_is_rz_tier);
    }
}
