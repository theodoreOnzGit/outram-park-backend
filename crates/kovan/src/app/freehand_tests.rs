// SPDX-License-Identifier: AGPL-3.0-only
//! GitHub #2141: the graph digitiser's Freehand mode, driven headless with
//! real pointer events.
//!
//! What these pin down:
//!
//! 1. A held left-button drag in Freehand records every pointer event (not
//!    one per frame), draws as ink, and on release keeps the stroke's own
//!    path, in drawing order, within the declared tolerance; nothing is
//!    snapped to the image.
//! 2. Two strokes are two runs of ink, never joined; right-drag erases
//!    points out of the stored series and breaks the ink there.
//! 3. Zooming, and drawing the ink smoothed, change no stored coordinate.
//! 4. The exports say the data are freehand-reconstructed, and a saved
//!    freehand series re-opens with every point, in drawing order.

use super::tests::{graph_bodies, ingest_one, make_root};
use super::*;
use crate::digitiser::freehand::{self, FREEHAND_MARK};
use petir::mathf::RealMath;
use crate::entity::Access;

/// A 500 x 400 figure with two dark, overlapping oscillating curves, and a
/// linear calibration: x = 0..100 over columns 50..450, y = 0..50 over rows
/// 350..50. Axes locked, Freehand chosen.
fn freehand_app() -> DigitiseApp {
    let mut app = DigitiseApp::default();
    app.set_raster(
        PlotRaster::from_rgb_fn(500, 400, |c, r| {
            let x = c as f64;
            let a = 200.0 + 40.0 * (x / 15.0).r_sin();
            let b = 210.0 + 35.0 * (x / 13.0).r_sin();
            if (r as f64 - a).abs() < 1.2 || (r as f64 - b).abs() < 1.2 {
                [20, 20, 20]
            } else {
                [255, 255, 255]
            }
        }),
        String::new(),
    );
    app.digitiser.figure = "Fig. 4".into();
    app.digitiser.ref_px = [Some(50.0), Some(450.0), Some(350.0), Some(50.0)];
    app.digitiser.ref_val = ["0", "100", "0", "50"].map(String::from);
    app.lock_axes();
    assert!(app.digitiser.axes_locked, "{}", app.message);
    app.start_empty();
    app.digitiser.mode = ClickMode::Freehand;
    app
}

fn moved(p: Pos2) -> egui::Event {
    egui::Event::PointerMoved(p)
}

fn button(p: Pos2, b: egui::PointerButton, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: p,
        button: b,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// Everything stored about the live series' points.
fn stored(app: &DigitiseApp) -> Vec<(f64, f64, Option<f64>, Option<f64>)> {
    app.digitiser
        .dataset
        .as_ref()
        .map(|d| d.points.iter().map(|p| (p.x, p.y, p.x_px, p.y_px)).collect())
        .unwrap_or_default()
}

/// The path the test hand draws: along the first curve from column 80 to
/// 300, then back left to 240 a little lower (x is not monotonic).
fn hand_path() -> Vec<Pos2> {
    let mut path: Vec<Pos2> = (0..=220)
        .map(|i| {
            let x = 80.0 + i as f32;
            Pos2::new(x, 200.0 + 40.0 * (x / 15.0).r_sin())
        })
        .collect();
    path.extend((1..=60).map(|i| Pos2::new(300.0 - i as f32, 255.0 + 0.2 * i as f32)));
    path
}

/// One frame of the image panel, 560 x 440 points, with `events`.
fn step(
    shots: &mut super::headless_shot::Shooter,
    ctx: &egui::Context,
    app: &mut DigitiseApp,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    shots.frame_with_events(ctx, egui::vec2(560.0, 440.0), events, |ui| app.image_panel(ui))
}

#[test]
fn a_freehand_stroke_keeps_its_path_and_draws_as_ink() {
    let mut app = freehand_app();
    let mut shots = super::headless_shot::Shooter::default();
    let ctx = egui::Context::default();
    let size = egui::vec2(560.0, 440.0);
    let bg = ctx.global_style().visuals.panel_fill;
    let dir = std::env::var_os("KOVAN_SHOT_DIR").map(std::path::PathBuf::from);
    let tmp = tempfile::tempdir().unwrap();
    let out_dir = dir.unwrap_or_else(|| tmp.path().to_path_buf());

    for _ in 0..3 {
        let _ = step(&mut shots, &ctx, &mut app, Vec::new());
    }

    // Press at the start, then several pointer events in each frame: a fast
    // device reports more positions than the display draws frames.
    let path = hand_path();
    let _ = step(&mut shots, &ctx, &mut app, vec![moved(path[0]), button(path[0], egui::PointerButton::Primary, true)]);
    let mut frames = 0;
    for chunk in path[1..].chunks(4) {
        let _ = step(&mut shots, &ctx, &mut app, chunk.iter().map(|p| moved(*p)).collect());
        frames += 1;
    }
    assert!(
        app.digitiser.stroke.len() > frames + 1,
        "every pointer event is recorded: {} positions in {} frames",
        app.digitiser.stroke.len(),
        frames
    );
    // The image's top-left on screen, from the first recorded position.
    let raw = app.digitiser.stroke.clone();
    let offset = (path[0].x as f64 - raw[0].0, path[0].y as f64 - raw[0].1);
    let drawing = step(&mut shots, &ctx, &mut app, Vec::new());
    shots.save(&ctx, drawing, size, bg, &out_dir.join("digitiser-freehand-drawing.png"));
    assert!(stored(&app).is_empty(), "nothing is kept before the button comes up");

    let end = *path.last().unwrap();
    let _ = step(&mut shots, &ctx, &mut app, vec![button(end, egui::PointerButton::Primary, false)]);
    assert!(app.digitiser.stroke.is_empty());
    let d = app.digitiser.dataset.clone().unwrap();
    let kept: Vec<(f64, f64)> = d.points.iter().map(|p| (p.x_px.unwrap(), p.y_px.unwrap())).collect();
    // The stroke's own path: the recorded positions, simplified, nothing
    // snapped to the dark curves underneath.
    assert_eq!(kept, freehand::reconstruct(&raw, &app.digitiser.freehand));
    let image_path: Vec<(f64, f64)> =
        path.iter().map(|p| (p.x as f64 - offset.0, p.y as f64 - offset.1)).collect();
    assert_eq!(kept.first(), image_path.first());
    assert_eq!(kept.last(), image_path.last());
    for p in &image_path {
        let gap = kept
            .windows(2)
            .map(|s| freehand::distance_to_segment(*p, s[0], s[1]))
            .fold(f64::MAX, f64::min);
        assert!(gap <= freehand::DEFAULT_TOLERANCE_PX + 1e-9, "{p:?} is {gap} px from the kept path");
    }
    assert!(kept.len() < image_path.len() / 2, "{} of {}", kept.len(), image_path.len());
    // Drawing order, not sorted by x: the stroke turns back at column 300.
    let turn = kept.iter().position(|p| p.0 == 300.0 - offset.0).unwrap();
    assert!(turn < kept.len() - 1);
    assert!(kept[turn + 1].0 < kept[turn].0);
    // Values come through the calibration, as for any placed point.
    let p0 = &d.points[0];
    let (x0, y0) = d.calibration.point_at(kept[0].0, kept[0].1);
    assert_eq!((p0.x, p0.y), (x0, y0));
    assert!(d.digitised_by.ends_with(FREEHAND_MARK), "{}", d.digitised_by);
    assert_eq!(app.freehand_runs(), vec![kept.clone()]);
    assert!(d.points.iter().all(|p| p.stroke == Some(1)), "one stroke, number 1");
    let kept_shot = step(&mut shots, &ctx, &mut app, Vec::new());
    shots.save(&ctx, kept_shot, size, bg, &out_dir.join("digitiser-freehand-kept.png"));

    // A second stroke, elsewhere: appended, and a run of its own.
    let second: Vec<Pos2> = (0..=80).map(|i| Pos2::new(120.0 + i as f32, 120.0 + 0.3 * i as f32)).collect();
    let _ = step(&mut shots, &ctx, &mut app, vec![moved(second[0]), button(second[0], egui::PointerButton::Primary, true)]);
    for p in &second[1..] {
        let _ = step(&mut shots, &ctx, &mut app, vec![moved(*p)]);
    }
    let _ = step(&mut shots, &ctx, &mut app, vec![button(second[80], egui::PointerButton::Primary, false)]);
    let after_two = stored(&app);
    assert_eq!(after_two.len(), kept.len() + 2, "a straight stroke keeps its two ends");
    assert_eq!(app.freehand_runs().len(), 2, "two strokes are never joined");
    let numbers = |app: &DigitiseApp| -> Vec<u32> {
        let mut n: Vec<u32> =
            app.digitiser.dataset.as_ref().unwrap().points.iter().filter_map(|p| p.stroke).collect();
        n.dedup();
        n
    };
    assert_eq!(numbers(&app), vec![1, 2]);

    // Zoom, and smoothed ink: nothing stored moves.
    app.digitiser.pen.smooth = true;
    app.digitiser.zoom = 2.0;
    for _ in 0..3 {
        let _ = step(&mut shots, &ctx, &mut app, Vec::new());
    }
    app.digitiser.zoom = 1.0;
    for _ in 0..3 {
        let _ = step(&mut shots, &ctx, &mut app, Vec::new());
    }
    assert_eq!(stored(&app), after_two, "zoom and display smoothing change no coordinate");
    app.digitiser.pen.smooth = false;

    // Right-drag across the middle of the first stroke erases points from
    // the stored series, and the ink breaks there.
    let mid = kept[kept.len() / 3];
    let at = Pos2::new((mid.0 + offset.0) as f32, (mid.1 + offset.1) as f32);
    let _ = step(&mut shots, &ctx, &mut app, vec![moved(at), button(at, egui::PointerButton::Secondary, true)]);
    for k in 1..=8 {
        let _ = step(&mut shots, &ctx, &mut app, vec![moved(at + egui::vec2(k as f32, 0.0))]);
    }
    let _ = step(&mut shots, &ctx, &mut app, vec![button(at, egui::PointerButton::Secondary, false)]);
    let after_erase = stored(&app);
    assert!(after_erase.len() < after_two.len(), "the eraser removed points");
    // Only points under the eraser went: each one removed lay within the
    // eraser's 12 px of the 8 px sweep from `mid`.
    for gone in after_two.iter().filter(|p| !after_erase.contains(p)) {
        let (gx, gy) = (gone.2.unwrap(), gone.3.unwrap());
        let dx = (mid.0 - gx).max(gx - (mid.0 + 8.0)).max(0.0);
        let reach = dx.r_hypot(gy - mid.1);
        assert!(reach <= 12.0, "a point {reach} px from the sweep was erased");
    }
    assert_eq!(app.freehand_runs().len(), 3, "the first stroke's ink is split where it was erased");
    assert_eq!(numbers(&app), vec![1, 3, 2], "the rest of stroke 1 became stroke 3");
    let erased = step(&mut shots, &ctx, &mut app, Vec::new());
    shots.save(&ctx, erased, size, bg, &out_dir.join("digitiser-freehand-erased.png"));

    // The CSV with provenance says what the data are, and lists the points
    // in drawing order.
    let csv = app.digitiser.dataset.as_ref().unwrap().to_csv_string();
    assert!(csv.contains(&format!("{FREEHAND_MARK}\n")), "{csv}");
    let rows = csv.lines().filter(|l| !l.starts_with('#')).count();
    assert_eq!(rows, after_erase.len() + 1, "a header and one row per point");
    let xs: Vec<f64> = csv
        .lines()
        .filter(|l| !l.starts_with('#'))
        .skip(1)
        .map(|l| l.split(',').next().unwrap().parse::<f64>().unwrap())
        .collect();
    assert!(xs.windows(2).all(|w| w[0] <= w[1]), "the CSV is sorted by x, not drawing order");

    // The side panel's Freehand controls, at the panel's usual width.
    let panel = egui::vec2(420.0, 1100.0);
    for _ in 0..3 {
        let _ = shots.frame(&ctx, panel, |ui| app.side_panel(ui));
    }
    let out = shots.frame(&ctx, panel, |ui| app.side_panel(ui));
    shots.save(&ctx, out, panel, bg, &out_dir.join("digitiser-freehand-controls.png"));
}

#[test]
fn a_click_in_freehand_keeps_nothing_and_the_next_series_is_not_marked() {
    let mut app = freehand_app();
    app.digitiser.stroke = vec![(100.0, 100.0)];
    app.commit_freehand_stroke();
    assert!(stored(&app).is_empty(), "a click is not a stroke");
    assert!(!app.digitiser.dataset.as_ref().unwrap().digitised_by.contains(FREEHAND_MARK));

    app.digitiser.stroke = vec![(100.0, 100.0), (150.0, 120.0), (200.0, 100.0)];
    app.commit_freehand_stroke();
    assert_eq!(stored(&app).len(), 3);
    app.digitiser.series_name = "drawn".into();
    app.finish_series();
    let next = app.digitiser.dataset.as_ref().unwrap();
    assert!(!next.digitised_by.contains(FREEHAND_MARK), "{}", next.digitised_by);
    assert!(app.digitiser.completed_series[0].digitised_by.ends_with(FREEHAND_MARK));
}

/// Save a freehand series into a paper, re-open it through "Edit
/// digitisation", and every point comes back in drawing order, with the
/// freehand mark; saving again writes the same artifact.
#[test]
fn a_saved_freehand_series_reopens_in_drawing_order() {
    let (dir, root) = make_root();
    let citekey = ingest_one(&root, dir.path(), "Freehand Test", Access::Open);
    let mut app = DigitiseApp::default();
    app.home.open_dir(root.path());
    app.activate_paper(&citekey).unwrap();
    app.set_raster(PlotRaster::from_rgb_fn(500, 400, |_, _| [255, 255, 255]), String::new());
    app.digitiser.plot_setup = plot_setup::PlotSetup {
        figure: "Fig. 4".into(),
        x_min: "0".into(),
        x_max: "1000".into(),
        y_min: "0".into(),
        y_max: "16".into(),
        x_label: "Time (s)".into(),
        y_label: "Pressure (MPa)".into(),
        ..Default::default()
    };
    app.apply_plot_setup();
    app.digitiser.ref_px = [Some(40.0), Some(460.0), Some(380.0), Some(20.0)];
    app.lock_axes();
    app.start_empty();
    app.digitiser.mode = ClickMode::Freehand;
    // A transient that overshoots and comes back: x goes forward, back,
    // forward again.
    app.digitiser.stroke = vec![
        (60.0, 300.0),
        (120.0, 100.0),
        (180.0, 300.0),
        (150.0, 320.0),
        (240.0, 200.0),
    ];
    app.commit_freehand_stroke();
    let before: Vec<(f64, f64)> = stored(&app).iter().map(|p| (p.0, p.1)).collect();
    assert_eq!(before.len(), 5);
    app.save_into_project_then_read();
    assert!(!app.message_is_error, "{}", app.message);
    let bodies = graph_bodies(&app);
    assert_eq!(bodies.len(), 1);
    let id = bodies[0].0.clone();
    // The saved CSV is x, y sorted by x, so it plots as a curve in a
    // spreadsheet; the strokes are in the metadata table beside it.
    let xs: Vec<f64> = bodies[0]
        .1
        .lines()
        .filter_map(|l| l.split(',').next().and_then(|x| x.trim().parse::<f64>().ok()))
        .collect();
    assert_eq!(xs.len(), 5, "{}", bodies[0].1);
    assert!(xs.windows(2).all(|w| w[0] <= w[1]), "rows by x: {xs:?}");
    let md = app.active_paper.as_ref().unwrap().session.markdown().to_string();
    assert!(md.contains("freehand = [\"1:0 1:1 1:3 1:2 1:4\"]"), "{md}");

    app.route_crop(pdf_reader::CropResult::Plot(
        PlotRaster::from_rgb_fn(500, 400, |_, _| [255, 255, 255]),
        CropProvenance {
            page_index: 0,
            min: Pos2::ZERO,
            max: Pos2::new(500.0, 400.0),
            page_px: [0.0, 0.0],
            created_at: "2026-12-17T00:00:00Z".to_string(),
            author: "tester".to_string(),
            figure: "Fig. 4".to_string(),
            source_artifact_id: Some(id),
            important_for: None,
        },
    ));
    app.finish_plot_setup();
    let d = app.digitiser.dataset.as_ref().unwrap();
    let after: Vec<(f64, f64)> = d.points.iter().map(|p| (p.x, p.y)).collect();
    assert_eq!(after, before, "every point, in drawing order");
    assert!(d.points.iter().all(|p| p.stroke == Some(1)), "the stroke comes back");
    assert_eq!(app.freehand_runs().len(), 1, "and so does its ink");
    assert!(d.digitised_by.contains(FREEHAND_MARK), "{}", d.digitised_by);
    app.save_into_project_then_read();
    assert_eq!(graph_bodies(&app), bodies, "an untouched re-save writes the same artifact");
}
