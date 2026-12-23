//! The egui front end: one app, a rung at a time (the table is `table.rs`
//! (written by hand); the contract each rung meets is in [`crate::mc_demo::rungs`]).
//!
//! Built on the library's web-demo framework ([`crate::web_demo`]): its
//! [`Panel`], [`View`] and zoom buttons give the mobile-first layout, and its
//! [`Link`] keeps the physics in [`crate::mc_demo::engine`] (a thread natively, a Web
//! Worker in the browser), so this file only draws what the engine reports
//! and the page never freezes.

use petir::mathf::RealMath;
use crate::mc_demo::anim::{self, animated_speed, draw_track, energy_colour, fmt_energy, fmt_speed, fmt_time, Anim};
use crate::mc_demo::engine::{Event, Request, Tier};
use crate::mc_demo::history::{outcome_name, History, Stats};
use crate::mc_demo::keff::{
    clamp_to_caps, console_line, summary_lines, Generation, KeffConfig, KinfCase, KinfGeneration, LineStyle, CONSOLE_HEADER, MAX_GENERATIONS,
    MAX_PARTICLES, MIN_ACTIVE,
};
use crate::mc_demo::keffplot::{self, GenPoint, RefLine, RunShape};
use crate::mc_demo::raster::Slicer;
use crate::mc_demo::sweep::RecordedSweep;
use crate::mc_demo::walkdemo::{Outgoing, WalkDemo};
use crate::mc_demo::xs::{self, XsCurve};
use crate::mc_demo::rungs::Mode;
use crate::mc_demo::table::Rung;
use crate::web_demo::data_cache::Source;
use crate::web_demo::dock::{Dock, Edge, Split};
use crate::web_demo::lesson::{self, Rung as _};
use crate::web_demo::link::Link;
use crate::web_demo::loading::Loading;
use crate::web_demo::panel::Panel;
use crate::web_demo::platform::{autostart, now_s, set_query, set_title};
use crate::web_demo::view::{apply_zoom, scale_bar, zoom_buttons, View, Zoom};
use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use outram_mc_libs::physics::keff::{GenerationReport, HistoryCounts};
use outram_mc_libs::physics::track_output::TrackEvent;
use std::collections::VecDeque;

type McLink = Link<Request, Event>;


// ─── Loading ─────────────────────────────────────────────────────────────────

/// A load in progress: the library's job tracker plus what is being loaded.
struct LoadState {
    rung: Rung,
    /// The tier actually processed (after the rung's own choice).
    tier: Tier,
    loading: Loading,
    /// Per job: processed now, or read from the browser's cache (gh:#818).
    sources: Vec<Option<Source>>,
}

impl LoadState {
    fn new(rung: Rung, requested: Tier) -> Self {
        let tier = rung.tier(requested);
        let labels: Vec<&'static str> = rung.jobs_for(tier).iter().map(|j| j.0).collect();
        let sources = vec![None; labels.len()];
        Self { rung, tier, loading: Loading::new(labels, rung.job_weights(tier)), sources }
    }
    fn tolerance(&self) -> &'static str {
        match self.tier {
            Tier::Exact => "0.001 (NJOY's own)",
            Tier::NoData => "none needed for this view",
        }
    }
}

// ─── Watch: one neutron at a time ────────────────────────────────────────────

/// Animated neutrons kept in hand while running, so the animation never waits
/// on transport.
const PREFETCH: usize = 3;

struct Tracks {
    queue: VecDeque<History>,
    outstanding: usize,
    current: Option<Anim>,
    past: VecDeque<History>,
    stats: Stats,
    running: bool,
    /// Animate the current neutron to the end while stopped ("Next").
    single: bool,
    /// "Next" was pressed before its neutron had arrived.
    want_single: bool,
    keep: usize,
    dots: bool,
    /// Length of bright trail behind the neutron, cm; `None` draws it all.
    trail_cm: Option<f64>,
    /// Recorded histories to play again when the queue runs out (gh:#859);
    /// empty for live tracks, which ask the engine for more instead.
    replay: Vec<History>,
}

impl Tracks {
    /// A player of recorded tracks: no engine behind it, the same histories
    /// round and round until the live ones are ready.
    fn recorded(histories: Vec<History>, fast: bool) -> Self {
        Self {
            queue: histories.iter().cloned().collect(),
            outstanding: 0,
            current: None,
            past: VecDeque::new(),
            stats: Stats::default(),
            running: true,
            single: false,
            want_single: false,
            keep: if fast { 6 } else { 0 },
            dots: true,
            trail_cm: if fast { None } else { Some(80.0) },
            replay: histories,
        }
    }
    /// The player beside a Run k_eff (gh:#859): empty and stopped until the
    /// run is going, so every neutron it draws is born from the run's source.
    fn for_run(fast: bool) -> Self {
        Self { running: false, ..Self::recorded(Vec::new(), fast) }
    }
    fn new(link: &McLink, fast: bool, autostart: bool) -> Self {
        link.send(Request::Run { n: PREFETCH, animate: true });
        Self {
            queue: VecDeque::new(),
            outstanding: PREFETCH,
            current: None,
            past: VecDeque::new(),
            stats: Stats::default(),
            running: autostart,
            single: false,
            want_single: false,
            // A fast system's tracks are short: keep a few, whole.
            keep: if fast { 6 } else { 0 },
            dots: true,
            trail_cm: if fast { None } else { Some(80.0) },
            replay: Vec::new(),
        }
    }
    fn retire(&mut self, h: History) {
        self.past.push_back(h);
        while self.past.len() > self.keep {
            self.past.pop_front();
        }
    }
    fn start_next(&mut self) -> bool {
        if self.queue.is_empty() && !self.replay.is_empty() {
            self.queue.extend(self.replay.iter().cloned());
        }
        let Some(h) = self.queue.pop_front() else { return false };
        if let Some(a) = self.current.take() {
            if !a.counted {
                self.stats.add(&a.hist); // skipped past before it finished
            }
            self.retire(a.hist);
        }
        self.current = Some(Anim::new(h));
        true
    }
    fn count_if_finished(&mut self) {
        if let Some(a) = &mut self.current {
            if a.finished() && !a.counted {
                a.counted = true;
                self.stats.add(&a.hist);
            }
        }
    }
    fn top_up(&mut self, link: &McLink) {
        if !(self.running || self.want_single) {
            return;
        }
        let have = self.queue.len() + self.outstanding;
        if have < PREFETCH {
            let n = PREFETCH - have;
            link.send(Request::Run { n, animate: true });
            self.outstanding += n;
        }
    }
    fn receive(&mut self, h: History, animate: bool) {
        if !animate {
            self.stats.add(&h);
            self.retire(h);
            return;
        }
        self.outstanding = self.outstanding.saturating_sub(1);
        self.queue.push_back(h);
        if self.want_single && self.start_next() {
            self.want_single = false;
            self.single = true;
        }
    }
}

// ─── Power iteration: Watch (generations) and Run k_eff ──────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RunState {
    Idle,
    Running,
    Paused,
    Done,
}

/// What a button on the Run view asked for.
enum RunAction {
    None,
    Start,
    Pause,
    Resume,
    /// End the run where it is (the generation in flight is dropped).
    Stop,
}

/// One power iteration as the UI follows it, for both the Watch-generations
/// view and the Run k_eff console. The engine runs one generation per
/// request, so pausing is just not asking for the next.
struct Iteration {
    cfg: KeffConfig,
    state: RunState,
    gens: Vec<GenerationReport>,
    sites: Vec<[f32; 2]>,
    lines: Vec<String>,
    /// Counts and fission production summed over the ACTIVE generations.
    active_counts: HistoryCounts,
    active_production: f64,
    /// A step was asked for and its generation has not arrived yet.
    waiting: bool,
    started_at: f64,
    elapsed: f64,
    last_step_at: f64,
    /// Watch only: seconds between generations, so the spreading is visible.
    pace_s: f64,
    /// Started, and the engine has not yet said `KeffStarted`: whatever
    /// arrives before that is the tail of a run this one replaced (a
    /// generation in flight when it was stopped), and is dropped.
    awaiting_start: bool,
    /// Neutrons per second the last run measured on this device, for the
    /// next run's estimate.
    rate: Option<f64>,
    /// Run k_eff on the rung's worker pool ([`crate::mc_demo::benchpool`], gh:#907)
    /// instead of the engine link: the app feeds it the pool's generations.
    pooled: bool,
    /// Pooled: started by the reader, not yet handed to the pool (it may
    /// still be loading its data).
    pool_start: bool,
    /// Pooled: the pool's state in one line (workers, loading, failures).
    pool_line: String,
}

impl Iteration {
    fn new(cfg: KeffConfig, pace_s: f64) -> Self {
        Self {
            cfg,
            state: RunState::Idle,
            gens: Vec::new(),
            sites: Vec::new(),
            lines: Vec::new(),
            active_counts: HistoryCounts::default(),
            active_production: 0.0,
            waiting: false,
            started_at: 0.0,
            elapsed: 0.0,
            last_step_at: 0.0,
            pace_s,
            awaiting_start: false,
            rate: None,
            pooled: false,
            pool_start: false,
            pool_line: String::new(),
        }
    }
    /// The same, run on the rung's worker pool.
    fn pooled(cfg: KeffConfig) -> Self {
        Self { pooled: true, ..Self::new(cfg, 0.0) }
    }
    fn start(&mut self, link: &McLink) {
        let (cfg, pace, rate, pooled, line) = (self.cfg, self.pace_s, self.measured_rate().or(self.rate), self.pooled, std::mem::take(&mut self.pool_line));
        *self = Self::new(cfg, pace);
        self.rate = rate;
        self.state = RunState::Running;
        self.started_at = now_s();
        self.lines.extend(CONSOLE_HEADER.iter().map(|s| s.to_string()));
        if pooled {
            // The app hands the run to the pool (McApp::pump_pool).
            self.pooled = true;
            self.pool_start = true;
            self.pool_line = line;
            return;
        }
        self.awaiting_start = true;
        link.send(Request::KeffStart(cfg));
        link.send(Request::KeffStep);
        self.waiting = true;
    }
    fn pump(&mut self, link: &McLink) {
        if self.pooled {
            if self.state == RunState::Running {
                self.elapsed = now_s() - self.started_at;
            }
            return;
        }
        if self.state == RunState::Running {
            self.elapsed = now_s() - self.started_at;
            if !self.waiting && now_s() - self.last_step_at >= self.pace_s {
                link.send(Request::KeffStep);
                self.waiting = true;
            }
        }
    }
    /// The engine has started this run (`KeffStarted`).
    fn started(&mut self, sites: Vec<[f32; 2]>) {
        self.awaiting_start = false;
        self.sites = sites;
    }
    /// The engine says the run is over (`KeffDone`); ignored while it may
    /// still be about a replaced run.
    fn engine_done(&mut self, rung: Rung) {
        if !self.awaiting_start {
            self.done(rung);
        }
    }
    /// Neutrons per second over the generations this run has done, on this
    /// device (pauses excluded; in Watch it includes the pace between
    /// generations).
    fn measured_rate(&self) -> Option<f64> {
        (!self.gens.is_empty() && self.elapsed > 0.0).then(|| (self.cfg.n_particles * self.gens.len()) as f64 / self.elapsed)
    }
    fn receive(&mut self, g: Generation) {
        // A generation of a run already replaced or stopped is dropped: one
        // generation is one worker request, so Stop cannot cut one short.
        if self.awaiting_start || !matches!(self.state, RunState::Running | RunState::Paused) {
            return;
        }
        self.waiting = false;
        self.last_step_at = now_s();
        self.lines.push(console_line(&g.report));
        if g.report.active {
            self.active_counts.add(&g.report.counts);
            self.active_production += g.report.production;
        }
        if self.cfg.want_sites {
            self.sites = g.sites;
        }
        self.gens.push(g.report);
    }
    fn done(&mut self, rung: Rung) {
        if self.state == RunState::Done {
            return;
        }
        self.waiting = false;
        // Stopped while paused: the pause is not run time.
        if self.state == RunState::Running {
            self.elapsed = now_s() - self.started_at;
        }
        self.state = RunState::Done;
        let (m, e) = self.result();
        let lines = summary_lines(&self.active_counts, self.active_production, self.cfg, m, e, rung.reference());
        self.lines.extend(lines);
        self.lines.push(format!(" Wall time in this tab: {:.0} s", self.elapsed));
    }
    fn result(&self) -> (f64, f64) {
        self.gens.last().and_then(|g| g.k_mean).unwrap_or((f64::NAN, f64::NAN))
    }
    fn total_gens(&self) -> usize {
        self.cfg.n_inactive + self.cfg.n_active
    }
    /// The generations as the shared plots take them.
    fn points(&self) -> Vec<GenPoint> {
        self.gens.iter().map(GenPoint::from).collect()
    }
    fn shape(&self) -> RunShape {
        RunShape { n_inactive: self.cfg.n_inactive, total: self.total_gens() }
    }
}

// ─── A small k_inf case (gh:#549) ────────────────────────────────────────────

/// A finished (or stopped) `k_inf` run, kept for the session so the reader
/// builds up their own curve.
#[derive(Clone, Copy, Debug)]
struct KinfPoint {
    param: f64,
    mean: f64,
    sem: f64,
    /// Every generation ran (false: stopped early, drawn hollow).
    complete: bool,
    secs: f64,
    /// The settings and seed it ran with, printed beside it (gh:#876 item 5).
    cfg: KeffConfig,
}

/// The `k_inf` case as the UI follows it: one generation per request, so
/// stopping is not asking for the next.
struct KinfRun {
    /// On the rung's worker pool (gh:#908) rather than the page's one
    /// worker; `pool_start` asks the pool to start once it is ready, and
    /// `pool_line` says what the pool is doing.
    pooled: bool,
    pool_start: bool,
    pool_line: String,
    /// When Pause was pressed (the clock stops while paused).
    paused_at: Option<f64>,
    case: KinfCase,
    /// The slider: where the NEXT run goes.
    param: f64,
    cfg: KeffConfig,
    state: RunState,
    /// The parameter the current (or last) run is at.
    running_param: f64,
    gens: Vec<KinfGeneration>,
    waiting: bool,
    started_at: f64,
    elapsed: f64,
    /// Neutrons per second the last run measured on this device.
    rate: Option<f64>,
}

impl KinfRun {
    fn new(case: KinfCase) -> Self {
        Self {
            param: case.default,
            cfg: case.cfg,
            running_param: case.default,
            case,
            state: RunState::Idle,
            gens: Vec::new(),
            waiting: false,
            started_at: 0.0,
            elapsed: 0.0,
            rate: None,
            paused_at: None,
            pooled: false,
            pool_start: false,
            pool_line: String::new(),
        }
    }
    /// Pause or resume (gh:#876 item 5): a paused run asks for no further
    /// generation, and its clock stops.
    fn set_paused(&mut self, pause: bool) {
        match (self.state, pause) {
            (RunState::Running, true) => {
                self.state = RunState::Paused;
                self.paused_at = Some(now_s());
            }
            (RunState::Paused, false) => {
                self.state = RunState::Running;
                if let Some(t) = self.paused_at.take() {
                    self.started_at += now_s() - t;
                }
            }
            _ => {}
        }
    }
    fn start(&mut self, link: &McLink) {
        self.state = RunState::Running;
        self.running_param = self.param;
        self.gens.clear();
        self.started_at = now_s();
        self.elapsed = 0.0;
        if self.pooled {
            // The app's pool pump sends the arm and starts the run.
            self.pool_start = true;
            return;
        }
        link.send(Request::KinfStart { param: self.param, cfg: self.cfg });
        link.send(Request::KinfStep);
        self.waiting = true;
    }
    fn pump(&mut self, link: &McLink) {
        if self.state == RunState::Running {
            self.elapsed = now_s() - self.started_at;
            if !self.waiting && !self.pooled {
                link.send(Request::KinfStep);
                self.waiting = true;
            }
        }
    }
    fn receive(&mut self, g: KinfGeneration) {
        // A late generation of a run already replaced is ignored (one
        // generation is one worker request, so a stopped run's last one
        // still arrives).
        // One already asked for may land after Pause: it still counts.
        if matches!(self.state, RunState::Running | RunState::Paused) && g.param == self.running_param && g.index == self.gens.len() {
            self.waiting = false;
            self.gens.push(g);
        }
    }
    /// The engine says a run is over (`KinfDone`): this one ends only if its
    /// last generation is in, so the tail of a replaced run cannot end it.
    fn engine_done(&mut self) -> Option<KinfPoint> {
        if self.gens.last().is_some_and(|g| g.index + 1 >= g.total) {
            self.finish(true)
        } else {
            None
        }
    }
    /// End the run (finished, or stopped by the reader); the point it reached.
    fn finish(&mut self, complete: bool) -> Option<KinfPoint> {
        if !matches!(self.state, RunState::Running | RunState::Paused) {
            return None;
        }
        self.state = RunState::Done;
        self.waiting = false;
        self.elapsed = now_s() - self.started_at;
        if !self.gens.is_empty() && self.elapsed > 0.0 {
            self.rate = Some((self.cfg.n_particles * self.gens.len()) as f64 / self.elapsed);
        }
        let g = self.gens.last()?;
        (g.sem.is_finite() && g.sem > 0.0).then_some(KinfPoint { param: g.param, mean: g.mean, sem: g.sem, complete, secs: self.elapsed, cfg: self.cfg })
    }
}

// ─── The app ─────────────────────────────────────────────────────────────────

/// What the main view shows.
#[allow(clippy::large_enum_variant)] // held by value: the workspace forbids `Box<T>`
enum Screen {
    Tracks(Tracks),
    Generations(Iteration),
    Run(Iteration),
    Kinf(KinfRun),
    Geometry(Slicer),
    Layers(Layers),
    /// The lattice bed beside the DEM bed (gh:#787).
    Beds(crate::mc_demo::beds::BedsView),
    /// The rung's own demo (gh:#785, [`crate::mc_demo::walkdemo`]).
    Walk(WalkDemo),
    /// The whole HTR-10 core on a worker pool (gh:#786), with its bed N and
    /// its control rods (gh:#1025) set in one place (maintainer 2026-10-25).
    /// The core itself (pool, rods, runs) is [`McApp::core`], held by the app
    /// so its pool and processed data outlive a switch to another view or
    /// rung (gh:#818); this holds the right dock's slices and records.
    Core(crate::mc_demo::htr10::rods::RodsView),
}

/// Send a rung demo's messages to the worker.
fn send_walk(link: Option<&McLink>, out: Vec<Outgoing>) {
    if let Some(link) = link {
        for o in out {
            link.send(match o {
                Outgoing::Raster(r) => Request::Raster(r),
                Outgoing::Walk(m) => Request::Walk(m),
            });
        }
    }
}

#[allow(clippy::large_enum_variant)]
enum Phase {
    Loading(LoadState),
    Ready(Screen),
    Failed(String),
}

/// Watch mode has two views where the rung has generations to show.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WatchView {
    Neutrons,
    Generations,
    /// The rung's small `k_inf` case (gh:#549).
    Kinf,
    /// A live slice of the assembled geometry, the zoom ladder (gh:#528).
    Geometry,
    /// A recorded sweep read with a slider, beside the geometry (gh:#528).
    Layers,
    /// The lattice bed beside a DEM-poured random bed (gh:#787).
    Beds,
    /// The rung's own demo (gh:#785).
    Demo,
    /// The whole core, live on a worker pool (gh:#786): bed N and control
    /// rods (gh:#1025) in one tab since 2026-10-25 (`?view=rods`, the old
    /// "Control rods" tab, opens it too).
    Core,
}

impl WatchView {
    /// `?view=` in the URL (`neutrons`, `generations`, `pitch`).
    fn name(self) -> &'static str {
        match self {
            WatchView::Neutrons => "neutrons",
            WatchView::Generations => "generations",
            WatchView::Kinf => "pitch",
            WatchView::Geometry => "geometry",
            WatchView::Layers => "layers",
            WatchView::Beds => "beds",
            WatchView::Demo => "demo",
            WatchView::Core => "core",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        let all = [WatchView::Neutrons, WatchView::Generations, WatchView::Kinf, WatchView::Geometry, WatchView::Layers, WatchView::Beds, WatchView::Demo, WatchView::Core];
        // `fuel` is the htr10 rung's name for its k_inf view; `rods` was the
        // control rods' own tab until it joined the whole core (2026-10-25).
        match s {
            "fuel" => return Some(WatchView::Kinf),
            "rods" => return Some(WatchView::Core),
            _ => {}
        }
        all.into_iter().find(|v| v.name() == s)
    }
    /// The view a rung can show: a rung without tracks opens on its geometry,
    /// and a view the rung does not have falls back to the first it has.
    fn for_rung(self, rung: Rung) -> Self {
        let has = |v: WatchView| match v {
            WatchView::Neutrons => rung.has_tracks(),
            WatchView::Generations => rung.watch_generations().is_some(),
            WatchView::Kinf => rung.kinf_case().is_some(),
            WatchView::Geometry => rung.raster_info().is_some(),
            WatchView::Layers => rung.sweep().is_some(),
            WatchView::Beds => rung.beds(),
            WatchView::Demo => rung.walk_demo().is_some(),
            WatchView::Core => rung.has_core_pool(),
        };
        if has(self) {
            return self;
        }
        [WatchView::Neutrons, WatchView::Core, WatchView::Geometry, WatchView::Layers, WatchView::Kinf, WatchView::Demo].into_iter().find(|&v| has(v)).unwrap_or(WatchView::Neutrons)
    }
}

/// The `layers` view: the recorded sweep and the bed at the slider's N.
struct Layers {
    sweep: RecordedSweep,
    n: f64,
    slicer: Slicer,
}

/// Whether load job `index` is already reported done.
fn job_done(l: &LoadState, index: usize) -> bool {
    l.loading.job_secs.get(index).is_some_and(Option::is_some)
}

/// The rung's Watch views, in tab order.
fn watch_views(rung: Rung) -> Vec<WatchView> {
    [WatchView::Neutrons, WatchView::Core, WatchView::Geometry, WatchView::Layers, WatchView::Beds, WatchView::Generations, WatchView::Kinf, WatchView::Demo]
        .into_iter()
        .filter(|&v| v.for_rung(rung) == v)
        .collect()
}

/// Which tab the Watch row shows as current, or `None` for no row: in Watch
/// mode on a rung with more than one view, in every phase, loading and
/// failed included (gh:#876 item 4).
fn picker_shows(mode: Mode, now: WatchView, views: &[WatchView]) -> Option<WatchView> {
    (mode == Mode::Watch && views.len() > 1).then_some(now)
}

/// A Watch tab's label. The two live runs say what differs between them
/// (gh:#876 item 4, maintainer 2026-10-16; no "low statistics", item 5):
/// the whole core with its leakage, against the rung's k∞ case.
fn view_label(w: WatchView, kinf_tab: &str) -> String {
    match w {
        WatchView::Neutrons => "One neutron at a time".into(),
        WatchView::Generations => "Whole generations".into(),
        WatchView::Kinf => kinf_tab.into(),
        WatchView::Geometry => "Geometry (zoom ladder)".into(),
        WatchView::Layers => "Layers (recorded k)".into(),
        WatchView::Beds => "Liberties: lattice vs random bed".into(),
        WatchView::Demo => "The demo".into(),
        WatchView::Core => "Whole core: layers, rods, live k_eff".into(),
    }
}

/// Where a tap on the rung row, the mode switch or the Watch views asks to
/// go.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Target {
    rung: Rung,
    mode: Mode,
    view: WatchView,
}

/// "Sure anot?" (gh:#876 item 2, maintainer 2026-10-16): a tap that would
/// leave a running or paused k_eff / k_inf run is held here until the reader
/// confirms, because a stray thumb on another demo used to cancel a long run
/// at once. Nothing is held while no run is in progress.
#[derive(Default)]
struct SwitchGuard {
    pending: Option<Target>,
}

impl SwitchGuard {
    /// The target to go to now, or `None` while it waits for the answer.
    fn request(&mut self, to: Target, busy: bool) -> Option<Target> {
        if busy {
            self.pending = Some(to);
            None
        } else {
            Some(to)
        }
    }
    /// "Keep running" (the default): forget the tap, leave the run alone.
    fn keep(&mut self) {
        self.pending = None;
    }
    /// "Cancel run and switch": the held target.
    fn confirm(&mut self) -> Option<Target> {
        self.pending.take()
    }
}

/// Whether leaving the screen would throw away a run in progress: a Run
/// k_eff, a Watch-generations or a k_inf run that is going or paused. The
/// whole-core view's pool survives a switch (gh:#818), so it does not count.
fn run_in_progress(phase: &Phase) -> bool {
    let live = |s: RunState| matches!(s, RunState::Running | RunState::Paused);
    match phase {
        Phase::Ready(Screen::Run(it) | Screen::Generations(it)) => live(it.state),
        Phase::Ready(Screen::Kinf(k)) => live(k.state),
        _ => false,
    }
}

pub struct McApp {
    /// The Gruvbox theme (`bugis`), Dark by default; the side panel's
    /// selector switches it.
    theme: bugis::Theme,
    /// A switch held for "Sure anot?" (gh:#876 item 2).
    guard: SwitchGuard,
    /// The start-up link's query, kept for the k∞ and whole-core views,
    /// which are built later: a link's `particles=&inactive=&active=&seed=`
    /// presets their settings too (gh:#876 item 5).
    startup_query: Vec<(String, String)>,
    link: Option<McLink>,
    rung: Rung,
    mode: Mode,
    watch_view: WatchView,
    load_id: u32,
    /// Rung and processed tier of the data the engine holds (once ready).
    loaded: Option<(Rung, Tier)>,
    phase: Phase,
    view: View,
    panel: Panel,
    /// The bottom dock of every run with a geometry: k_eff, entropy, the run's
    /// buttons and its console (maintainer, 2026-10-25).
    keff_dock: Dock,
    /// The HTR-10 core's right dock: the top and control-rod views and the
    /// reference graphs.
    views_dock: Dock,
    title: String,
    load_timings: Vec<(&'static str, f64)>,
    load_total_s: f64,
    /// The "speed at 1 eV" slider, cm/s; reset to the rung's default when the
    /// rung changes.
    speed_at_1ev: f64,
    /// The Run k_eff panel's settings (reset to the rung's default with it).
    run_cfg: KeffConfig,
    /// Text size of the Run view (its + / − change it).
    run_text: f32,
    /// `?autostart`, read once at start-up (the URL is rewritten later).
    autostart: bool,
    /// Drawn inside another simulator's window ([`McApp::hosted`], gh:#1763):
    /// the host owns the page's URL, title, theme and side panel, so the app
    /// touches none of them.
    hosted: bool,
    /// The σ(E) panel (gh:#549): curves from the loaded data (empty until
    /// the worker sends them, and for a rung without the panel), which are
    /// shown, and whether the panel is on.
    xs: Vec<XsCurve>,
    xs_shown: Vec<bool>,
    xs_on: bool,
    /// The reader's finished `k_inf` runs this session, for the loaded rung.
    kinf_points: Vec<KinfPoint>,
    /// The whole-core view, made the first time it is shown and then kept
    /// for the session: its worker pool, their processed data and any run
    /// survive a switch to another view or rung (gh:#818; until 2026-10-09
    /// the view was rebuilt on every switch and the old pool's workers,
    /// about 545 MB each, were left running unreachable).
    core: Option<crate::mc_demo::htr10::core::screen::CoreScreen>,
    /// Where the loaded rung's data came from, per job (gh:#818).
    data_sources: Vec<Source>,
    /// Cache notes this session (misses with a reason, storage notes).
    data_notes: Vec<String>,
    /// What the cache holds, as the engine last reported it.
    cache_info: Option<String>,
    /// Recorded tracks played over the geometry while the rung's data load
    /// (gh:#859, [`crate::mc_demo::recorded`]); `None` once live tracks take over, or
    /// for a rung or view that ships none.
    recorded: Option<Tracks>,
    /// Run k_eff's neutrons, drawn on the geometry beside the plots
    /// (gh:#859); `None` outside Run mode and for a rung without tracks.
    run_tracks: Option<Tracks>,
    /// The worker pool a benchmark rung's Run k_eff runs on (gh:#905,
    /// #907), started when its Run view first opens and kept while the rung
    /// stays loaded, so a second run reuses the workers' data.
    bench: Option<crate::mc_demo::benchpool::BenchPool>,
    /// To start the pool's workers (each repaints the page on an event).
    ctx: egui::Context,
    /// The load being processed on a pool of workers before the engine
    /// reads it from the cache ([`crate::mc_demo::prime_pool`]); browser only.
    prime: Option<crate::mc_demo::prime_pool::PrimePool>,
}

impl McApp {
    pub fn new(cc: &eframe::CreationContext<'_>, rung: Rung, mode: Mode) -> Self {
        Self::start(&cc.egui_ctx, rung, mode, crate::web_demo::platform::query_pairs(), false)
    }

    /// The app inside another simulator's window (gh:#1763; first host,
    /// `htgr_sim_v1`'s MC page), opened on what `query` says, the same
    /// `rung`, `mode`, `view`, Run settings and rod keys the demo's own URL
    /// takes (`[("rung", "htr10"), ("view", "core")]` is the HTR-10 whole
    /// core). The host draws [`McApp::controls`] in its side panel and
    /// [`McApp::main_view`] in its central view, and calls [`McApp::pump`]
    /// once a frame; the app leaves the page's URL, title and theme alone.
    /// In the browser its workers run [`crate::mc_demo::worker_js`], which
    /// the host points at the demo's own worker before this call.
    pub fn hosted(ctx: &egui::Context, query: Vec<(String, String)>) -> Self {
        let (rung, mode) = crate::mc_demo::rungs::start(&query);
        Self::start(ctx, rung, mode, query, true)
    }

    fn start(egui_ctx: &egui::Context, rung: Rung, mode: Mode, query: Vec<(String, String)>, hosted: bool) -> Self {
        // The energy colours are chosen against a dark ground, so the page
        // ~~stays dark rather than following a light system theme~~ opens in
        // Gruvbox Dark (the shared `bugis` theme, 2026-11-02); Light is the
        // reader's choice in the side panel's selector.
        // Gruvbox Dark (the shared `bugis` theme); the side panel's selector
        // switches it.
        if !hosted {
            bugis::Theme::default().apply(egui_ctx);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let link = {
            let ctx = egui_ctx.clone();
            Ok::<McLink, String>(crate::web_demo::link::start_native(crate::mc_demo::engine::McEngine::default(), move || ctx.request_repaint()))
        };
        #[cfg(target_arch = "wasm32")]
        let link = crate::web_demo::link::start_web::<Request, Event>(egui_ctx.clone(), crate::mc_demo::worker_js(), Event::Error);
        // `?workers=` (gh:#786), read before `switch` rewrites the URL.
        let _ = crate::mc_demo::htr10::core::screen::remember_query();
        let mut app = Self {
            theme: bugis::Theme::default(),
            guard: SwitchGuard::default(),
            startup_query: Vec::new(),
            link: None,
            rung,
            mode,
            watch_view: crate::web_demo::platform::query_value(&query, "view")
                .and_then(WatchView::parse)
                .unwrap_or(WatchView::Neutrons),
            load_id: 0,
            loaded: None,
            phase: Phase::Failed(String::new()),
            view: View::new(rung.half_extent()),
            panel: Panel::default(),
            keff_dock: Dock::new(Edge::Bottom, "k_eff · entropy"),
            views_dock: Dock::new(Edge::Right, "Views"),
            title: String::new(),
            load_timings: Vec::new(),
            load_total_s: 0.0,
            speed_at_1ev: rung.info().spectrum.default_speed_at_1ev(),
            run_cfg: rung.run_default().unwrap_or(KeffConfig {
                n_particles: 1000,
                n_inactive: 10,
                n_active: 20,
                seed: 1,
                point_source: false,
                want_sites: false,
            }),
            run_text: 13.0,
            autostart: if hosted { crate::web_demo::platform::query_value(&query, "autostart").is_some() } else { autostart() },
            hosted,
            xs: Vec::new(),
            xs_shown: Vec::new(),
            xs_on: true,
            kinf_points: Vec::new(),
            core: None,
            bench: None,
            prime: None,
            ctx: egui_ctx.clone(),
            data_sources: Vec::new(),
            data_notes: Vec::new(),
            cache_info: None,
            recorded: None,
            run_tracks: None,
        };
        // `?particles=&inactive=&active=&seed=` (natively `--particles` …)
        // preset the Run k_eff settings (gh:#859).
        app.run_cfg = run_cfg_from_query(app.run_cfg, &query);
        app.startup_query = query;
        match link {
            Ok(l) => {
                l.send(Request::CacheInfo);
                app.link = Some(l);
                app.switch(rung, mode);
            }
            Err(e) => app.phase = Phase::Failed(format!("could not start the physics worker: {e}")),
        }
        app
    }

    /// The tier a mode asks for: Run k_eff and the k_inf view need cross
    /// sections; another Watch view asks for none, and a rung whose Watch
    /// transports neutrons answers 0.001 regardless
    /// ([`crate::mc_demo::rungs::McRung::tier`]), so its data load once and serve
    /// every mode (gh:#876 item 3). Only `htr10` and `dhshort`, whose other
    /// views draw geometry or a recorded sweep, take the `NoData` answer.
    fn tier_for(mode: Mode, view: WatchView) -> Tier {
        match (mode, view) {
            (Mode::Run, _) | (Mode::Watch, WatchView::Kinf) => Tier::Exact,
            (Mode::Watch, _) => Tier::NoData,
        }
    }

    /// A tap asking to go to `to`: at once, or held for "Sure anot?" while a
    /// run is in progress ([`SwitchGuard`]).
    fn go(&mut self, to: Target) {
        if let Some(t) = self.guard.request(to, run_in_progress(&self.phase)) {
            self.watch_view = t.view;
            self.switch(t.rung, t.mode);
        }
    }

    /// The "Sure anot?" dialog while a switch is held. GUI drawing (the test
    /// rule's exception); the decision is [`SwitchGuard`], tested.
    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        if self.guard.pending.is_none() {
            return;
        }
        let mut keep = false;
        let mut go = false;
        let r = egui::Modal::new(egui::Id::new("sure-anot")).show(ctx, |ui| {
            ui.set_max_width(320.0);
            ui.heading("Sure anot?");
            ui.label("Switching demos will cancel your running k_eff simulation.");
            ui.add_space(12.0);
            let w = ui.available_width();
            let size = Vec2::new(w, crate::web_demo::panel::HIDE_PX);
            if ui.add(egui::Button::new(RichText::new("Keep running").size(18.0).strong()).min_size(size)).clicked() {
                keep = true;
            }
            ui.add_space(16.0);
            if ui.add(egui::Button::new(RichText::new("Cancel run and switch").size(16.0).color(ui.visuals().error_fg_color)).min_size(size)).clicked() {
                go = true;
            }
        });
        // A tap outside the dialog or Escape keeps the run too.
        if keep || (!go && r.should_close()) {
            self.guard.keep();
        } else if go {
            if let Some(t) = self.guard.confirm() {
                self.watch_view = t.view;
                self.switch(t.rung, t.mode);
            }
        }
    }

    /// Go to a rung and mode: reload the data if what is loaded will not do,
    /// otherwise just change the screen.
    fn switch(&mut self, rung: Rung, mode: Mode) {
        let mode = if rung.has_run() { mode } else { Mode::Watch };
        if rung != self.rung {
            self.speed_at_1ev = rung.info().spectrum.default_speed_at_1ev();
            self.view = View::new(rung.half_extent());
            self.watch_view = WatchView::Neutrons;
            self.kinf_points.clear();
            // Another rung's Run k_eff pool: its workers' memory goes back.
            if let Some(b) = self.bench.take() {
                b.terminate();
            }
            if let Some(c) = rung.run_default() {
                self.run_cfg = c;
            }
        }
        self.rung = rung;
        self.mode = mode;
        self.watch_view = self.watch_view.for_rung(rung);
        self.set_url();
        let need = rung.tier(Self::tier_for(mode, self.watch_view));
        let ok = match self.loaded {
            // 0.001 data serve every view; a NoData load serves only views
            // that need no cross sections.
            Some((r, t)) => r == rung && (t == need || t == Tier::Exact),
            None => false,
        };
        if ok && !matches!(self.phase, Phase::Loading(_)) {
            self.enter_screen();
        } else {
            self.load_id += 1;
            self.loaded = None;
            self.xs.clear();
            self.xs_shown.clear();
            self.phase = Phase::Loading(LoadState::new(rung, need));
            self.recorded = Self::recorded_player(rung, mode, self.watch_view);
            self.start_load(rung, need);
        }
    }

    /// Start load `self.load_id`: in a browser, a load of two or more jobs
    /// is first processed on a pool of workers into the shared cache
    /// ([`crate::mc_demo::prime_pool`]), and the engine is sent its `Load` when they
    /// finish; otherwise the engine processes it alone. A pool still working
    /// for an earlier load is stopped (what it finished stays cached).
    fn start_load(&mut self, rung: Rung, tier: Tier) {
        if let Some(p) = self.prime.take() {
            p.terminate();
        }
        #[cfg(target_arch = "wasm32")]
        {
            use crate::web_demo::pool::{plan, Device};
            let plan = plan(Device::probe(), crate::mc_demo::prime_pool::worker_mb(rung), crate::mc_demo::htr10::core::screen::forced_workers());
            match crate::mc_demo::prime_pool::PrimePool::start(&self.ctx, plan, rung, tier, self.load_id) {
                Some(Ok(p)) => {
                    log::info!("{}: data on {} workers ({})", rung.info().name, p.workers(), p.plan.reason);
                    self.prime = Some(p);
                    return;
                }
                Some(Err(e)) => self.data_notes.push(format!("Data workers could not start ({e}); processing in one worker.")),
                None => {}
            }
        }
        if let Some(link) = &self.link {
            link.send(Request::Load { id: self.load_id, rung, tier });
        }
    }

    /// One frame of a load's processing pool: its progress into the load,
    /// and, when it is done (or a worker failed), the engine's `Load`.
    fn pump_prime(&mut self, ctx: &egui::Context) {
        let Some(p) = self.prime.as_mut() else { return };
        let (events, outcome) = p.pump();
        let (id, rung, tier) = (p.id, p.rung, p.tier);
        self.handle(ctx, events);
        match outcome {
            crate::mc_demo::prime_pool::Outcome::Working => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            done => {
                if let crate::mc_demo::prime_pool::Outcome::Failed(m) = done {
                    self.data_notes.push(m);
                }
                if let Some(p) = self.prime.take() {
                    p.terminate();
                }
                if id == self.load_id {
                    if let Some(link) = &self.link {
                        link.send(Request::Load { id, rung, tier });
                    }
                }
            }
        }
    }

    /// The recorded tracks to play while `rung` loads: only for the view
    /// they illustrate (Watch, one neutron at a time) and only where the rung
    /// ships a readable file. A file that does not decode is logged and the
    /// view waits for the data, as a rung without one does.
    fn recorded_player(rung: Rung, mode: Mode, view: WatchView) -> Option<Tracks> {
        if mode != Mode::Watch || view != WatchView::Neutrons {
            return None;
        }
        match crate::mc_demo::recorded::histories(rung.recorded_tracks()?) {
            Ok(h) if !h.is_empty() => Some(Tracks::recorded(h, rung.info().spectrum == anim::Spectrum::Fast)),
            Ok(_) => None,
            Err(e) => {
                log::warn!("{}: recorded tracks unreadable: {e}", rung.info().name);
                None
            }
        }
    }

    /// The URL says what is on screen, so a shared link opens it.
    fn set_url(&self) {
        if self.hosted {
            return;
        }
        let view = (self.mode == Mode::Watch && self.watch_view != WatchView::Neutrons).then(|| self.watch_view.name());
        match view {
            Some(v) => set_query(&[("rung", self.rung.name()), ("mode", self.mode.name()), ("view", v)]),
            None => set_query(&[("rung", self.rung.name()), ("mode", self.mode.name())]),
        }
    }

    /// Start the rung's Run k_eff pool if it is not running for this rung
    /// (gh:#907); a pool for another rung is stopped first. `mb` is one
    /// worker's memory ([`crate::mc_demo::rungs::McRung::run_pool_mb`]).
    fn ensure_bench(&mut self, mb: f64) {
        if self.bench.as_ref().is_some_and(|b| b.rung == self.rung) {
            return;
        }
        if let Some(b) = self.bench.take() {
            b.terminate();
        }
        let plan = crate::web_demo::pool::plan(crate::web_demo::pool::Device::probe(), mb, crate::mc_demo::htr10::core::screen::forced_workers());
        log::info!("Run k_eff pool for {}: {} workers ({})", self.rung.info().name, plan.workers, plan.reason);
        match crate::mc_demo::benchpool::BenchPool::start(&self.ctx, plan, self.rung, Tier::Exact) {
            Ok(b) => self.bench = Some(b),
            Err(e) => log::error!("Run k_eff pool: {e}"),
        }
    }

    /// One frame of a pooled Run k_eff (gh:#907): the pool's events in, the
    /// reader's Start / Pause / Stop out, its generations into the console
    /// and plots, and the run's own traced neutrons onto the geometry.
    fn pump_pool(bench: Option<&mut crate::mc_demo::benchpool::BenchPool>, it: &mut Iteration, tracks: Option<&mut Tracks>, rung: Rung) {
        let Some(b) = bench else {
            it.pool_line = "the worker pool could not be started".into();
            return;
        };
        let notes = b.pump();
        let n = b.workers();
        it.pool_line = match (&b.state, b.failed()) {
            (_, Some(e)) => format!("Worker pool: {e}"),
            (None, _) => format!("Worker pool: {n} workers loading the data, {:.0} % ({:.0} s)", 100.0 * b.load_progress(), now_s() - b.started_s),
            (Some(s), _) => format!("Worker pool: {} of {n} workers ready ({})", s.live_workers(), b.plan.reason),
        };
        if let Some(s) = b.state.as_mut() {
            if it.pool_start {
                match s.start_run(it.cfg, now_s()) {
                    Ok(()) => {
                        it.pool_start = false;
                        it.lines.push(format!(" Running on {} workers.", s.live_workers()));
                    }
                    Err(e) => it.pool_line = format!("Worker pool: {e}"),
                }
            }
            let going = s.keff.run.as_ref().is_some_and(|r| r.going());
            if going {
                s.set_paused(it.state == RunState::Paused);
                if it.state == RunState::Done {
                    s.stop_run();
                }
                if let Some(why) = s.keff.run.as_ref().and_then(|r| r.failed.clone()) {
                    if it.state != RunState::Done {
                        it.lines.push(format!(" {why}"));
                        it.done(rung);
                    }
                }
            }
        }
        let mut tracks = tracks;
        for note in notes {
            match note {
                crate::mc_demo::htr10::core::pool::Note::Generation(g) => {
                    if let Some(t) = tracks.as_deref_mut() {
                        for (i, track) in &g.gen.tracks {
                            if let Some(first) = track.states.first() {
                                let h = History::from_track(*i as u64, first.r, first.energy, true, track.clone());
                                t.receive(h, true);
                            }
                        }
                    }
                    it.receive(crate::mc_demo::benchpool::generation(&g, it.cfg));
                }
                crate::mc_demo::htr10::core::pool::Note::RunDone => it.done(rung),
            }
        }
    }

    /// One frame of a pooled `k_inf` run (gh:#908): the arm and the start
    /// out once the pool is ready, Pause / Stop through, generations in as
    /// the view's own `KinfGeneration`s. The finished point, if the run
    /// ended this frame.
    fn pump_kinf_pool(bench: Option<&mut crate::mc_demo::benchpool::BenchPool>, k: &mut KinfRun) -> Option<KinfPoint> {
        let Some(b) = bench else {
            k.pool_line = "the worker pool could not be started".into();
            return None;
        };
        let notes = b.pump();
        let n = b.workers();
        k.pool_line = match (&b.state, b.failed()) {
            (_, Some(e)) => format!("Worker pool: {e}"),
            (None, _) => format!("Worker pool: {n} workers loading the data, {:.0} % ({:.0} s)", 100.0 * b.load_progress(), now_s() - b.started_s),
            (Some(s), _) => format!("Worker pool: {} of {n} workers ready ({})", s.live_workers(), b.plan.reason),
        };
        if b.state.is_some() && k.pool_start {
            b.set_arm(k.running_param);
        }
        if let Some(s) = b.state.as_mut() {
            if k.pool_start {
                match s.start_run(k.cfg, now_s()) {
                    Ok(()) => k.pool_start = false,
                    Err(e) => k.pool_line = format!("Worker pool: {e}"),
                }
            }
            if s.keff.run.as_ref().is_some_and(|r| r.going()) {
                s.set_paused(k.state == RunState::Paused);
                if k.state == RunState::Done {
                    s.stop_run();
                }
            }
        }
        let total = k.cfg.n_inactive + k.cfg.n_active;
        let mut point = None;
        for note in notes {
            match note {
                crate::mc_demo::htr10::core::pool::Note::Generation(g) => {
                    let (mean, sem) = g.gen.k_mean.unwrap_or((f64::NAN, f64::NAN));
                    k.receive(KinfGeneration { param: k.running_param, index: g.gen.index, total, active: g.gen.active, k: g.gen.k, mean, sem });
                }
                crate::mc_demo::htr10::core::pool::Note::RunDone => point = k.engine_done().or(point),
            }
        }
        point
    }

    /// Build the screen for the current rung, mode and view, on loaded data.
    fn enter_screen(&mut self) {
        self.recorded = None;
        self.run_tracks = None;
        if let (Mode::Run, Some(mb)) = (self.mode, self.rung.run_pool_mb()) {
            self.ensure_bench(mb);
        }
        // The k∞ view's pool (gh:#908), started with the view as Run's is.
        if let (Mode::Watch, WatchView::Kinf, Some(mb)) = (self.mode, self.watch_view, self.rung.kinf_pool_mb()) {
            self.ensure_bench(mb);
        }
        let Some(link) = &self.link else { return };
        let fast = self.rung.info().spectrum == anim::Spectrum::Fast;
        self.phase = Phase::Ready(match (self.mode, self.watch_view, self.rung.watch_generations()) {
            (Mode::Run, _, _) => {
                let mut it = match self.rung.run_pool_mb() {
                    Some(_) => Iteration::pooled(self.run_cfg),
                    None => Iteration::new(self.run_cfg, 0.0),
                };
                if self.autostart {
                    it.start(link);
                }
                self.run_tracks = self.rung.has_tracks().then(|| Tracks::for_run(fast));
                Screen::Run(it)
            }
            (Mode::Watch, WatchView::Generations, Some(cfg)) => {
                let mut it = Iteration::new(cfg, 0.6);
                it.start(link);
                Screen::Generations(it)
            }
            (Mode::Watch, WatchView::Geometry, _) if self.rung.raster_info().is_some() => {
                let info = self.rung.raster_info().expect("checked");
                let (start, param) = (info.start, info.param);
                Screen::Geometry(Slicer::new(info, start, param))
            }
            (Mode::Watch, WatchView::Layers, _) if self.rung.sweep().is_some() => {
                let sweep = self.rung.sweep().expect("checked");
                let n = sweep.default;
                let info = self.rung.raster_info().expect("a sweep rung draws its geometry");
                Screen::Layers(Layers { slicer: Slicer::new(info, 0, n), sweep, n })
            }
            (Mode::Watch, WatchView::Beds, _) if self.rung.beds() => Screen::Beds(crate::mc_demo::beds::BedsView::new()),
            (Mode::Watch, WatchView::Core, _) if self.rung.has_core_pool() && self.rung.raster_info().is_some() => {
                // Made once and kept (gh:#818): coming back to this view
                // finds the pool, its data and any run as they were.
                let info = self.rung.raster_info().expect("checked");
                if self.core.is_none() {
                    let mut c = crate::mc_demo::htr10::core::screen::CoreScreen::new(info.clone(), self.speed_at_1ev, self.autostart);
                    c.cfg = run_cfg_from_query(c.cfg, &self.startup_query);
                    c.rods = crate::mc_demo::htr10::rods::RodControls::from_query(&self.startup_query);
                    // gh:#1142: `?temps=fuel:900,...` (°C) sets the zone
                    // temperatures the pool starts at.
                    c.temps = crate::mc_demo::htr10::core::screen::temperatures_from_query(&self.startup_query);
                    c.temps_c = nee_soon::htr10_rmc::zones::Htr10Zone::ALL
                        .map(|z| crate::mc_demo::htr10::core::screen::celsius(c.temps.get(z)));
                    // `?sic=free-gas` (2026-12-18): SiC's Si and C free gas.
                    c.sic_free_gas = crate::mc_demo::htr10::core::screen::sic_free_gas_from_query(&self.startup_query);
                    c.sic_free_gas_want = c.sic_free_gas;
                    self.core = Some(c);
                }
                let sel = self.core.as_ref().map_or(crate::mc_demo::htr10::rods::S3_ROD, |c| c.rods.selected);
                Screen::Core(crate::mc_demo::htr10::rods::RodsView::new(info, sel, self.rung.sweep()))
            }
            (Mode::Watch, WatchView::Kinf, _) if self.rung.kinf_case().is_some() => {
                let mut k = KinfRun::new(self.rung.kinf_case().expect("checked"));
                k.cfg = run_cfg_from_query(k.cfg, &self.startup_query);
                k.pooled = self.rung.kinf_pool_mb().is_some();
                if self.autostart {
                    k.start(link);
                }
                Screen::Kinf(k)
            }
            (Mode::Watch, WatchView::Demo, _) if self.rung.walk_demo().is_some() => {
                Screen::Walk(WalkDemo::new(self.rung.walk_demo().expect("checked")))
            }
            (Mode::Watch, _, _) => Screen::Tracks(Tracks::new(link, fast, self.autostart)),
        });
    }

    fn handle(&mut self, ctx: &egui::Context, events: Vec<Event>) {
        let rung = self.rung;
        for e in events {
            match (&mut self.phase, e) {
                (_, Event::Error(m)) => self.phase = Phase::Failed(m),
                // A job a processing worker already did keeps its time and
                // source when the engine's load reads it back from the cache.
                (Phase::Loading(l), Event::JobStarted { id, index }) if id == self.load_id && !job_done(l, index) => l.loading.job_started(index),
                (Phase::Loading(l), Event::JobDone { id, index, secs, source }) if id == self.load_id && !job_done(l, index) => {
                    l.loading.job_done(index, secs);
                    if let Some(s) = l.sources.get_mut(index) {
                        *s = Some(source);
                    }
                }
                (_, Event::DataNote(m)) => {
                    log::warn!("nuclear-data cache: {m}");
                    self.data_notes.push(m);
                }
                (_, Event::CacheInfo(m)) => self.cache_info = Some(m),
                (Phase::Loading(l), Event::Ready { id }) if id == self.load_id => {
                    self.data_sources = l.sources.iter().flatten().cloned().collect();
                    log::info!("{} data: {}", l.rung.info().title, Source::summarize(self.data_sources.iter()));
                    if let Some(link) = &self.link {
                        link.send(Request::CacheInfo);
                    }
                    self.load_timings = l.loading.timings();
                    self.load_total_s = now_s() - l.loading.started;
                    self.loaded = Some((l.rung, l.tier));
                    self.enter_screen();
                    // The σ(E) panel's curves, computed once in the worker.
                    if let Some(link) = &self.link {
                        link.send(Request::XsCurves);
                    }
                }
                (Phase::Ready(Screen::Geometry(sl)), Event::Raster { req, map, secs }) => sl.receive(ctx, req, map, secs),
                (Phase::Ready(Screen::Layers(ly)), Event::Raster { req, map, secs }) => ly.slicer.receive(ctx, req, map, secs),
                (Phase::Ready(Screen::Walk(w)), Event::Raster { req, map, secs }) => w.receive_raster(ctx, req, map, secs),
                (Phase::Ready(Screen::Walk(w)), Event::Walk(m)) => {
                    if let Err(e) = w.receive(&m) {
                        self.phase = Phase::Failed(e);
                    }
                }
                (Phase::Ready(Screen::Core(v)), Event::Raster { req, map, secs }) => match self.core.as_mut() {
                    // Three slicers share the worker: the main slice, and the
                    // dock's side and top slices.
                    Some(c) if c.slicer.awaits(&req) => c.slicer.receive(ctx, req, map, secs),
                    _ => v.receive(ctx, req, map, secs),
                },
                // The reader's DEM pour (gh:#1244) runs in this page's own
                // worker, whatever is on screen.
                (_, Event::Core(crate::mc_demo::htr10::core::CoreEv::Pour(e))) => {
                    if let Some(c) = self.core.as_mut() {
                        c.pour.on_event(e, now_s());
                    }
                }
                (_, Event::Core(crate::mc_demo::htr10::core::CoreEv::PourDiagnostics(w))) => {
                    if let Some(c) = self.core.as_mut() {
                        c.pour.on_diagnostics(&w);
                    }
                }
                (_, Event::XsCurves(c)) => {
                    self.xs_shown = vec![true; c.len()];
                    self.xs = c;
                }
                (Phase::Ready(Screen::Kinf(k)), Event::KinfGeneration(g)) => k.receive(g),
                (Phase::Ready(Screen::Kinf(k)), Event::KinfDone) => {
                    if let Some(p) = k.engine_done() {
                        self.kinf_points.push(p);
                    }
                }
                (Phase::Ready(Screen::Tracks(t)), Event::History { h, animate }) => t.receive(h, animate),
                (Phase::Ready(Screen::Run(_)), Event::History { h, animate }) => {
                    if let Some(t) = self.run_tracks.as_mut() {
                        t.receive(h, animate);
                    }
                }
                (Phase::Ready(Screen::Generations(it) | Screen::Run(it)), Event::KeffStarted { sites }) => it.started(sites),
                (Phase::Ready(Screen::Generations(it) | Screen::Run(it)), Event::Generation(g)) => it.receive(g),
                (Phase::Ready(Screen::Generations(it) | Screen::Run(it)), Event::KeffDone) => it.engine_done(rung),
                _ => {}
            }
        }
    }

    fn title_now(&mut self, ctx: &egui::Context) {
        let name = self.rung.info().title;
        let t = match &self.phase {
            Phase::Loading(l) => {
                // What an unattended browser check reads (gh:#859).
                let rec = self.recorded.as_ref().map_or(String::new(), |r| format!(" · recorded tracks: {} played, {} in the file", r.stats.histories, r.replay.len()));
                format!("{name} · loading {}/{} · {}{rec}", l.loading.done(), l.loading.labels.len(), l.loading.status_line())
            }
            Phase::Ready(Screen::Tracks(r)) => format!(
                "{name} · {} neutrons · {} fission · {} capture · {} leak",
                r.stats.histories, r.stats.fissions, r.stats.captures, r.stats.leaks
            ),
            Phase::Ready(Screen::Generations(it) | Screen::Run(it)) => {
                // The running mean too, so an unattended browser check can
                // read the result (gh:#859).
                let (m, e) = it.result();
                let k = if m.is_finite() { format!(" · k = {m:.5} ± {e:.5} · {:.0} s", it.elapsed) } else { String::new() };
                let h = it.gens.last().and_then(|g| g.entropy).map_or(String::new(), |h| format!(" · entropy {h:.3} bits"));
                let tr = self.run_tracks.as_ref().map_or(String::new(), |t| format!(" · {} neutrons drawn", t.stats.histories));
                format!("{name} · generation {}/{} · {:?}{k}{h}{tr}", it.gens.len(), it.total_gens(), it.state)
            }
            Phase::Ready(Screen::Kinf(k)) => {
                let at = match k.case.choices.iter().find(|c| c.0 == k.running_param) {
                    Some((_, label)) => format!("{} {label}", k.case.param.0),
                    None => format!("{} {:.4} {}", k.case.param.0, k.running_param, k.case.param.1),
                };
                let mean = k.gens.last().filter(|g| g.mean.is_finite()).map_or(String::new(), |g| format!(" · k∞ = {:.5} ± {:.5} · {:.0} s", g.mean, g.sem, k.elapsed));
                format!("{name} · k∞, {at} · generation {}/{} · {:?}{mean}", k.gens.len(), k.cfg.n_inactive + k.cfg.n_active, k.state)
            }
            Phase::Ready(Screen::Geometry(sl)) => {
                let state = if sl.busy() { "slicing" } else if sl.settled() { "slice ready" } else { "waiting" };
                format!("{name} · geometry: {} · {state}", sl.info.ladder[sl.preset].label)
            }
            Phase::Ready(Screen::Layers(ly)) => {
                let state = if ly.slicer.busy() { "slicing" } else if ly.slicer.settled() { "slice ready" } else { "waiting" };
                format!("{name} · layers N = {} · {state}", ly.n)
            }
            Phase::Ready(Screen::Beds(_)) => format!("{name} · liberties: lattice vs random bed"),
            Phase::Ready(Screen::Walk(w)) => format!("{name} · {}", w.status()),
            // What an unattended browser check reads: the core's state, its
            // rods and any live sweep.
            Phase::Ready(Screen::Core(_)) => format!(
                "{name} · {} · control rods · {}{}",
                self.core.as_ref().map(|c| c.title()).unwrap_or_default(),
                self.core.as_ref().map(|c| crate::mc_demo::htr10::rods::summary(&c.rods.rods)).unwrap_or_default(),
                self.core.as_ref().filter(|c| c.sweep.is_some()).map(|c| format!(" · live: {}", c.sweep_status)).unwrap_or_default()
            ),
            Phase::Failed(e) => format!("{name} · FAILED · {e}"),
        };
        if t != self.title {
            if !self.hosted {
                set_title(ctx, &t);
            }
            self.title = t;
        }
    }
}

impl eframe::App for McApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.pump(&ctx);
        let mut panel = std::mem::take(&mut self.panel);
        panel.show(ui, "Monte Carlo", |ui| {
            // The shared Gruvbox Dark/Light selector (GUI drawing).
            bugis::selector(ui, &mut self.theme);
            self.side_panel(ui);
        });
        self.panel = panel;
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.main_view(ui));
    }
}

impl McApp {
    /// The status line the demo puts in the page title: the rung, its state
    /// and, on the HTR-10 core, its rods and any live sweep. A host shows it
    /// where it likes (gh:#1763).
    pub fn status(&self) -> &str {
        &self.title
    }

    /// The HTR-10 whole core's finished runs, oldest first, for a host that
    /// turns pairs of them into coefficients (gh:#1763); empty until the
    /// core has run.
    pub fn core_runs(&self) -> &[crate::mc_demo::htr10::core::screen::FinishedRun] {
        self.core.as_ref().map_or(&[], |c| &c.finished)
    }

    /// The side panel's contents (rung, mode, the run's settings, the
    /// core's rods and coefficients), for a host's own panel (gh:#1763).
    /// GUI drawing code: reached by no test (it needs a live egui frame).
    pub fn controls(&mut self, ui: &mut egui::Ui) {
        self.side_panel(ui);
    }

    /// The main view (geometry, tracks, the core and its docks) in all of
    /// `ui`'s available space, with the switch-confirm dialog.
    /// GUI drawing code: reached by no test (it needs a live egui frame).
    pub fn main_view(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.confirm_dialog(&ctx);
        self.canvas(ui);
    }

    /// Once a frame, before drawing: the worker's events, the pools and the
    /// core's pump, which keep going whatever is on screen (gh:#818).
    pub fn pump(&mut self, ctx: &egui::Context) {
        let ctx = ctx.clone();
        if let Some(link) = &self.link {
            let events = link.drain();
            self.handle(&ctx, events);
        }
        self.pump_prime(&ctx);
        if let (Phase::Ready(s), Some(link)) = (&mut self.phase, &self.link) {
            match s {
                Screen::Tracks(t) => t.top_up(link),
                Screen::Run(it) if it.pooled => {
                    // The run's own traced neutrons come with its generations.
                    if let Some(t) = self.run_tracks.as_mut() {
                        t.running = true;
                    }
                    Self::pump_pool(self.bench.as_mut(), it, self.run_tracks.as_mut(), self.rung);
                    it.pump(link);
                    if it.state == RunState::Running || self.bench.as_ref().is_some_and(|b| b.state.is_none()) {
                        ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    }
                }
                Screen::Generations(it) | Screen::Run(it) => {
                    // Run mode's drawn neutrons: asked for only while the
                    // run is going, so each is born from its source.
                    if let Some(t) = self.run_tracks.as_mut() {
                        t.running = it.state == RunState::Running;
                        t.top_up(link);
                    }
                    it.pump(link);
                    if it.state == RunState::Running {
                        ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    }
                }
                Screen::Kinf(k) if k.pooled => {
                    k.elapsed = if k.state == RunState::Running { now_s() - k.started_at } else { k.elapsed };
                    if let Some(p) = Self::pump_kinf_pool(self.bench.as_mut(), k) {
                        self.kinf_points.push(p);
                    }
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                Screen::Kinf(k) => {
                    k.pump(link);
                    if k.state == RunState::Running {
                        ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    }
                }
                // Raster requests go out from the main view, which knows its size.
                Screen::Geometry(_) | Screen::Layers(_) | Screen::Beds(_) => {}
                Screen::Walk(w) => send_walk(Some(link), w.pump()),
                Screen::Core(_) => {}
            }
        }
        // The core's pool keeps working whatever is on screen (gh:#818): its
        // relays, generations and runs go on behind another view or rung.
        if let Some(c) = self.core.as_mut() {
            c.pump(&ctx);
            for r in c.take_pour_out() {
                if let Some(link) = &self.link {
                    link.send(Request::Core(r));
                }
            }
        }
        if matches!(self.phase, Phase::Loading(_)) {
            // Elapsed time and the progress bar keep moving between events.
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        self.title_now(&ctx);
    }
}

// ─── Side panel ──────────────────────────────────────────────────────────────

impl McApp {
    fn side_panel(&mut self, ui: &mut egui::Ui) {
        // Rung and mode.
        let rung = lesson::picker(ui, self.rung);
        let mut mode = self.mode;
        if self.rung.has_run() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Mode:");
                ui.selectable_value(&mut mode, Mode::Watch, "Watch (illustration)");
                ui.selectable_value(&mut mode, Mode::Run, "Run k_eff (true MC)");
            });
        }
        if (rung, mode) != (self.rung, self.mode) {
            self.go(Target { rung, mode, view: self.watch_view });
        }
        ui.strong(self.rung.info().title);
        lesson::whats_happening(ui, self.rung);
        ui.separator();

        let mut want_view: Option<WatchView> = None;
        let link = self.link.as_ref();
        let rung = self.rung;
        let views = watch_views(rung);
        // One Watch tab row, in the same place on every screen and in every
        // phase, loading and failed included, so no view strands the reader
        // (gh:#876 item 4: k∞'s eight-tape load used to hide it).
        if let Some(now) = picker_shows(self.mode, self.watch_view, &views) {
            let kinf_tab = rung.kinf_case().map_or("k∞", |c| c.tab);
            want_view = Self::watch_view_picker(ui, now, &views, kinf_tab);
            ui.separator();
        }
        match &mut self.phase {
            Phase::Loading(l) => Self::loading_panel(ui, l),
            Phase::Failed(e) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("Failed: {e}"));
            }
            Phase::Ready(Screen::Tracks(t)) => {
                Self::tracks_panel(ui, t, link, rung, &mut self.speed_at_1ev);
                Self::xs_controls(ui, &self.xs, &mut self.xs_shown, &mut self.xs_on);
            }
            Phase::Ready(Screen::Generations(it)) => Self::generations_panel(ui, it, link),
            Phase::Ready(Screen::Kinf(k)) => {
                if let Some(p) = Self::kinf_panel(ui, k, link, &self.kinf_points, rung) {
                    self.kinf_points.push(p);
                }
            }
            Phase::Ready(Screen::Run(it)) => Self::run_panel(ui, it, link, &mut self.run_cfg, rung),
            Phase::Ready(Screen::Geometry(sl)) => Self::geometry_panel(ui, sl),
            Phase::Ready(Screen::Layers(ly)) => Self::layers_panel(ui, ly),
            Phase::Ready(Screen::Beds(b)) => b.panel(ui),
            Phase::Ready(Screen::Walk(w)) => send_walk(link, w.panel(ui)),
            Phase::Ready(Screen::Core(v)) => {
                if let Some(c) = self.core.as_mut() {
                    c.panel(ui, &v.curves);
                }
            }
        }
        if let Some(v) = want_view {
            // A view may need other data (htr10's k_inf loads its tapes):
            // `switch` reloads only if what is loaded will not do.
            self.go(Target { rung: self.rung, mode: self.mode, view: v });
        }

        ui.separator();
        egui::CollapsingHeader::new("What this is — and is not").default_open(false).show(ui, |ui| {
            for line in self.rung.notes() {
                ui.label(format!("• {line}"));
            }
        });
        if !self.load_timings.is_empty() {
            egui::CollapsingHeader::new(format!("Data processing: {:.0} s", self.load_total_s)).show(ui, |ui| {
                for (l, s) in &self.load_timings {
                    ui.label(format!("{l:<16} {s:6.1} s"));
                }
            });
        }
        self.cache_panel(ui);
    }

    /// The shared nuclear-data cache (gh:#818): where this rung's data came
    /// from, what the cache holds, its notes, and the "Clear" control. GUI
    /// drawing (the test rule's exception); the decisions are
    /// `Source::summarize` and the engine's `ClearCache` / `CacheInfo`.
    fn cache_panel(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.strong("Nuclear data");
        if !self.data_sources.is_empty() {
            ui.label(format!("This rung's data: {}.", Source::summarize(self.data_sources.iter())));
        }
        if let Some(c) = self.core.as_ref().and_then(|c| c.pool.as_ref()) {
            ui.label(format!("Whole-core pool: {}.", c.state.data_source()));
        }
        ui.label(format!("Cache: {}.", self.cache_info.as_deref().unwrap_or("asking…")));
        ui.weak("Processed nuclides are kept in this browser (IndexedDB, this site only), keyed by each tape's contents, the processing settings and the code version, so a reload, another demo page or a discarded tab reads them back instead of processing again.");
        ui.horizontal_wrapped(|ui| {
            if ui.add(egui::Button::new("🗑 Clear cached nuclear data").min_size(egui::vec2(0.0, 36.0))).clicked() {
                if let Some(link) = &self.link {
                    link.send(Request::ClearCache);
                }
                self.cache_info = None;
            }
            if ui.add(egui::Button::new("↻ Refresh").min_size(egui::vec2(0.0, 36.0))).clicked() {
                if let Some(link) = &self.link {
                    link.send(Request::CacheInfo);
                }
            }
        });
        if !self.data_notes.is_empty() {
            egui::CollapsingHeader::new(format!("Cache notes ({})", self.data_notes.len())).default_open(true).show(ui, |ui| {
                for n in self.data_notes.iter().rev().take(12) {
                    ui.colored_label(ui.visuals().warn_fg_color, n);
                }
            });
        }
    }

    /// The rung's views (`views`, from [`WatchView::for_rung`]).
    /// The Watch tabs as thumb-sized buttons (gh:#876 item 4), the current
    /// one highlighted; `kinf_tab` is the rung's own label for its k∞ view.
    /// GUI drawing (the test rule's exception); which views it lists and
    /// when it shows are [`picker_shows`] and [`view_label`], tested.
    fn watch_view_picker(ui: &mut egui::Ui, now: WatchView, views: &[WatchView], kinf_tab: &str) -> Option<WatchView> {
        let mut v = now;
        ui.label("Watch:");
        ui.horizontal_wrapped(|ui| {
            for &w in views {
                let b = egui::Button::selectable(w == now, RichText::new(view_label(w, kinf_tab)).size(15.0)).min_size(Vec2::new(0.0, 40.0));
                if ui.add(b).clicked() {
                    v = w;
                }
            }
        });
        (v != now).then_some(v)
    }

    fn geometry_panel(ui: &mut egui::Ui, sl: &mut Slicer) {
        ui.label("Zoom ladder: each step is a slice of the core the recorded runs used, drawn in this tab's worker.");
        let mut go = None;
        ui.horizontal_wrapped(|ui| {
            for (i, p) in sl.info.ladder.iter().enumerate() {
                if ui.selectable_label(i == sl.preset, p.label).clicked() {
                    go = Some(i);
                }
            }
        });
        if let Some(i) = go {
            sl.go(i);
        }
        Self::slice_legend(ui, sl);
    }

    fn slice_legend(ui: &mut egui::Ui, sl: &Slicer) {
        ui.weak(format!("Source: {}. Last slice: {:.1} s in the worker.", sl.info.source, sl.last_secs));
        ui.strong("In this slice");
        for (c, name) in sl.present() {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                ui.painter().rect_filled(r, 2.0, c);
                ui.label(name.to_lowercase());
            });
        }
    }

    fn layers_panel(ui: &mut egui::Ui, ly: &mut Layers) {
        ui.add(egui::Slider::new(&mut ly.n, ly.sweep.range.0..=ly.sweep.range.1).step_by(1.0).fixed_decimals(0).text(ly.sweep.param));
        ly.slicer.param = ly.n;
        for d in ly.sweep.details(ly.n) {
            ui.label(d);
        }
        ui.weak("Recorded results only: nothing is computed here. The bed beside the plot is built in the worker at this N.");
        egui::CollapsingHeader::new("Deliberate liberties of the record").default_open(true).show(ui, |ui| {
            for n in &ly.sweep.notes {
                ui.label(format!("• {n}"));
            }
        });
        Self::slice_legend(ui, &ly.slicer);
    }

    /// The σ(E) panel's switch and one toggle per curve.
    fn xs_controls(ui: &mut egui::Ui, curves: &[XsCurve], shown: &mut [bool], on: &mut bool) {
        if curves.is_empty() {
            return;
        }
        ui.separator();
        ui.checkbox(on, "σ(E) panel beside the picture");
        if *on {
            for (c, s) in curves.iter().zip(shown.iter_mut()) {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(14.0, 12.0), Sense::hover());
                    ui.painter().line_segment([r.left_center(), r.right_center()], Stroke::new(2.0, xs::colour(c.channel, &bugis::Ink::of_ui(ui))));
                    ui.checkbox(s, c.label.as_str());
                });
            }
            ui.weak(
                "The cross sections this tab processed for transport (RECONR + BROADR, and the moderator's S(α,β) law below its \
                 cutoff), read through the same call the collisions use, decimated for drawing (each of 900 log bins keeps its \
                 highest and lowest point). The dot rides the neutron's energy; a cross marks where it was captured or fissioned. \
                 The strip under the graph, on the same energy axis, is this neutron's energy after each collision, \
                 collision number running down.",
            );
        }
    }

    /// The `k_inf` case's controls. Returns a point if the reader stopped a run.
    fn kinf_panel(ui: &mut egui::Ui, k: &mut KinfRun, link: Option<&McLink>, done: &[KinfPoint], rung: Rung) -> Option<KinfPoint> {
        let mut stopped = None;
        ui.strong(k.case.title);
        Self::kinf_slider(ui, k, 0.0);
        let going = matches!(k.state, RunState::Running | RunState::Paused);
        if k.pooled && !k.pool_line.is_empty() {
            ui.weak(&k.pool_line);
            ui.weak(crate::mc_demo::keff::POOL_TIP);
        }
        ui.add_enabled_ui(!going, |ui| {
            settings_grid(ui, "kinf_cfg", &mut k.cfg);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Defaults").clicked() {
                    k.cfg = k.case.cfg;
                }
                // Repeat the record (gh:#876 item 5): same settings and seed.
                if ui.button(format!("Recorded settings ({})", crate::mc_demo::keff::settings_line(&k.case.record_cfg))).clicked() {
                    k.cfg = k.case.record_cfg;
                }
            });
        });
        match (k.state, k.gens.last()) {
            (RunState::Running, Some(g)) => {
                if let Some(l) = crate::mc_demo::keff::eta_line(k.cfg.n_particles, g.total, k.gens.len(), k.elapsed) {
                    ui.label(l);
                }
            }
            _ => {
                ui.weak(crate::mc_demo::keff::plan_line(&k.cfg, k.rate));
            }
        }
        let page = crate::web_demo::platform::page_url();
        crate::mc_demo::keff::settings_link_row(ui, &crate::mc_demo::keff::settings_link(&page, rung.name(), Mode::Watch.name(), Some(WatchView::Kinf.name()), &k.cfg));
        ui.horizontal(|ui| {
            if going {
                let paused = k.state == RunState::Paused;
                if ui.button(if paused { "▶ Resume" } else { "⏸ Pause" }).clicked() {
                    k.set_paused(!paused);
                }
                if ui.button("■ Stop").clicked() {
                    stopped = k.finish(false);
                }
            } else if ui.button("▶ Run").clicked() {
                if let Some(link) = link {
                    k.start(link);
                }
            }
        });
        let at = |v: f64| match k.case.choices.iter().find(|c| c.0 == v) {
            Some((_, label)) => format!("{} {label}", k.case.param.0),
            None => format!("{} {v:.4} {}", k.case.param.0, k.case.param.1),
        };
        if let Some(g) = k.gens.last() {
            ui.label(format!(
                "{}: generation {} of {} ({}), k = {:.4}{} · {:.0} s",
                at(g.param),
                g.index + 1,
                g.total,
                if g.active { "active" } else { "inactive" },
                g.k,
                if g.sem.is_finite() { format!(", mean {:.4} ± {:.4}", g.mean, g.sem) } else { String::new() },
                k.elapsed
            ));
        }
        if !done.is_empty() {
            ui.separator();
            ui.strong("Your runs");
            egui::Grid::new("kinf_done").num_columns(4).show(ui, |ui| {
                for p in done {
                    ui.label(at(p.param));
                    ui.label(format!("{:.4} ± {:.4}", p.mean, p.sem));
                    ui.weak(crate::mc_demo::keff::settings_line(&p.cfg));
                    ui.label(if p.complete { format!("{:.0} s", p.secs) } else { "stopped".into() });
                    ui.end_row();
                }
            });
            ui.weak(format!("{}.", crate::mc_demo::keff::build_stamp()));
        }
        egui::CollapsingHeader::new("What this run is — and is not").default_open(false).show(ui, |ui| {
            for n in &k.case.notes {
                ui.label(format!("• {n}"));
            }
        });
        stopped
    }

    /// The parameter slider, `width` px wide (0: the default width).
    fn kinf_slider(ui: &mut egui::Ui, k: &mut KinfRun, width: f32) {
        let (name, unit) = k.case.param;
        if !k.case.choices.is_empty() {
            // Discrete cases: one finger-sized button each.
            ui.horizontal(|ui| {
                ui.label(format!("{name}:"));
                for &(v, label) in &k.case.choices {
                    if ui.add(egui::Button::selectable(k.param == v, RichText::new(label).size(15.0)).min_size(Vec2::new(0.0, 30.0))).clicked() {
                        k.param = v;
                    }
                }
            });
            return;
        }
        ui.scope(|ui| {
            if width > 0.0 {
                ui.spacing_mut().slider_width = width;
            }
            ui.add(egui::Slider::new(&mut k.param, k.case.range.0..=k.case.range.1).step_by(0.005).text(format!("{name} ({unit})")));
        });
    }

    fn loading_panel(ui: &mut egui::Ui, l: &LoadState) {
        let now = now_s();
        ui.heading("Simulation loading…");
        ui.horizontal(|ui| {
            ui.spinner();
            ui.strong(format!("Processing ENDF files · {}", l.loading.status_line()));
        });
        ui.add(egui::ProgressBar::new(l.loading.fraction(now)).show_percentage().text(format!("rough · {:.0} s", now - l.loading.started)));
        ui.label(format!(
            "Every cross section is reconstructed from evaluated ENDF/B-VIII.0 data by OUTRAM PARK's own NJOY port \
             (RECONR + BROADR, tolerance {}), off the page's main thread, so the page stays live. Covariance data \
             are removed before download: transport never reads them.",
            l.tolerance()
        ));
        if let Some(note) = l.rung.loading_note(l.tier) {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        }
        ui.add_space(6.0);
        l.loading.grid(ui);
    }

    /// The speed slider: one unit everywhere ("speed at 1 eV"), with the
    /// equivalent at the rung's characteristic energy beside it.
    fn speed_slider(ui: &mut egui::Ui, rung: Rung, speed: &mut f64) {
        ui.add(
            egui::Slider::new(speed, 0.0001..=20_000.0)
                .logarithmic(true)
                .text("speed at 1 eV (cm/s)")
                .custom_formatter(|v, _| fmt_speed(v)),
        );
        let (e, name) = rung.info().spectrum.characteristic();
        ui.weak(format!(
            "= {} at {name}. Speed follows the neutron's real speed, v proportional to √E: neutrons slow down as they lose energy.",
            fmt_speed(animated_speed(e, *speed))
        ));
        if ui.button("Default speed").clicked() {
            *speed = rung.info().spectrum.default_speed_at_1ev();
        }
    }

    fn tracks_panel(ui: &mut egui::Ui, r: &mut Tracks, link: Option<&McLink>, rung: Rung, speed: &mut f64) {
        ui.horizontal(|ui| {
            let label = if r.running { "⏸ Stop" } else { "▶ Start" };
            if ui.button(label).clicked() {
                r.running = !r.running;
            }
            if ui.add_enabled(!r.running, egui::Button::new("Next neutron")).clicked() {
                if r.start_next() {
                    r.single = true;
                } else {
                    r.want_single = true;
                }
            }
            if ui.button("Clear").clicked() {
                r.past.clear();
            }
        });
        if ui.add_enabled(!r.running, egui::Button::new("Run 100 unanimated")).clicked() {
            if let Some(link) = link {
                link.send(Request::Run { n: 100, animate: false });
            }
        }
        Self::speed_slider(ui, rung, speed);
        ui.add(egui::Slider::new(&mut r.keep, 0..=40).text("past tracks kept"));
        let mut fade = r.trail_cm.is_some();
        ui.horizontal(|ui| {
            ui.checkbox(&mut fade, "fade the track behind the neutron");
            if fade {
                let mut v = r.trail_cm.unwrap_or(80.0);
                ui.add(egui::DragValue::new(&mut v).range(5.0..=2000.0).suffix(" cm"));
                r.trail_cm = Some(v);
            } else {
                r.trail_cm = None;
            }
        });
        ui.checkbox(&mut r.dots, "mark collisions");
        ui.weak("Zoom with + and − (or scroll / pinch), drag to pan, Reset to recentre.");

        ui.separator();
        ui.strong("This neutron");
        if let Some(a) = &r.current {
            let h = &a.hist;
            let (k, _) = a.head();
            let s = &h.track.states[k.min(h.track.states.len() - 1)];
            let scatters = h.track.states[..=k.min(h.track.states.len() - 1)].iter().filter(|s| s.event == TrackEvent::Scatter).count();
            let born = if h.from_fission { "at the last neutron's fission site" } else { "afresh (the last one did not fission)" };
            egui::Grid::new("now").num_columns(2).show(ui, |ui| {
                ui.label("number");
                ui.label(format!("#{}", h.index + 1));
                ui.end_row();
                ui.label("born");
                ui.label(born);
                ui.end_row();
                ui.label("birth energy");
                ui.label(fmt_energy(h.birth_energy_ev));
                ui.end_row();
                ui.label("energy now");
                ui.colored_label(energy_colour(s.energy, 255), fmt_energy(s.energy));
                ui.end_row();
                ui.label("drawn at");
                ui.label(fmt_speed(animated_speed(a.energy_now(), *speed)));
                ui.end_row();
                ui.label("scatters so far");
                ui.label(scatters.to_string());
                ui.end_row();
                ui.label("distance flown");
                ui.label(format!("{:.1} cm", a.shown_cm.min(a.total())));
                ui.end_row();
                ui.label("real flight time");
                ui.label(fmt_time(s.time));
                ui.end_row();
                if a.finished() {
                    ui.label("fate");
                    ui.strong(match h.outcome {
                        Some(TrackEvent::Fission) => "fission".to_string(),
                        Some(TrackEvent::Absorption) => "captured".to_string(),
                        Some(TrackEvent::Leak) => "leaked out".to_string(),
                        o => outcome_name(o).to_string(),
                    });
                    ui.end_row();
                }
            });
        } else {
            ui.weak("Press Start.");
        }

        ui.separator();
        let st = &r.stats;
        ui.strong(format!("All {} neutrons: how they ended", st.histories));
        if st.histories > 0 {
            Self::counts_grid(ui, &st.counts, st.other);
            egui::Grid::new("tot").num_columns(2).show(ui, |ui| {
                let n = st.histories as f64;
                ui.label("reached thermal (< 0.625 eV)");
                ui.label(format!("{:.0} %", 100.0 * st.thermalised as f64 / n));
                ui.end_row();
                ui.label("mean scatters");
                ui.label(format!("{:.1}", st.scatters as f64 / n));
                ui.end_row();
                ui.label("mean distance flown");
                ui.label(format!("{:.1} cm", st.path_cm / n));
                ui.end_row();
            });
            ui.weak("Counts from a handful of histories, not converged statistics.");
        }
        ui.separator();
        anim::energy_bar(ui);
        anim::legend_markers(ui, true);
        ui.add_space(4.0);
        rung.legend(ui);
    }

    /// Leaked / captured / fissioned, and fissions by incident energy.
    fn counts_grid(ui: &mut egui::Ui, c: &HistoryCounts, other: u64) {
        let t = c.tracked.max(1) as f64;
        let pct = |x: u64| format!("{x}  ({:.1} %)", 100.0 * x as f64 / t);
        egui::Grid::new(ui.next_auto_id()).num_columns(2).show(ui, |ui| {
            ui.label("leaked out");
            ui.label(pct(c.leaked));
            ui.end_row();
            ui.label("captured");
            ui.label(pct(c.captured));
            ui.end_row();
            ui.label("fissioned");
            ui.label(pct(c.fissions()));
            ui.end_row();
            if other > 0 {
                ui.colored_label(ui.visuals().error_fg_color, "other (a defect)");
                ui.label(other.to_string());
                ui.end_row();
            }
            let [b0, b1, b2] = c.fissions_by_energy;
            ui.label("fissions < 0.625 eV");
            ui.label(b0.to_string());
            ui.end_row();
            ui.label("fissions 0.625 eV – 100 keV");
            ui.label(b1.to_string());
            ui.end_row();
            ui.label("fissions > 100 keV");
            ui.label(b2.to_string());
            ui.end_row();
            if c.tracked > 0 {
                ui.label("non-leakage P_NL = 1 − L/N");
                ui.label(format!("{:.3}", 1.0 - c.leaked as f64 / t));
                ui.end_row();
            }
        });
    }

    fn generations_panel(ui: &mut egui::Ui, it: &mut Iteration, link: Option<&McLink>) {
        ui.label(format!(
            "A real power iteration: {} neutrons per generation, ALL starting at the centre (a deliberately bad \
             guess). Each dot is where a neutron of the next generation starts: a fission site of this one.",
            it.cfg.n_particles
        ));
        ui.horizontal(|ui| {
            match it.state {
                RunState::Running => {
                    if ui.button("⏸ Pause").clicked() {
                        it.state = RunState::Paused;
                    }
                }
                RunState::Paused => {
                    if ui.button("▶ Resume").clicked() {
                        it.state = RunState::Running;
                    }
                }
                _ => {}
            }
            if ui.button("Restart").clicked() {
                if let Some(link) = link {
                    it.start(link);
                }
            }
        });
        ui.add(egui::Slider::new(&mut it.pace_s, 0.0..=3.0).text("s between generations"));
        if let Some(g) = it.gens.last() {
            ui.label(format!(
                "Generation {} of {} ({}): k = {:.4}, entropy {}",
                g.index + 1,
                it.total_gens(),
                if g.active { "active" } else { "inactive" },
                g.k,
                g.entropy.map_or("–".into(), |h| format!("{h:.3} bits"))
            ));
            Self::counts_grid(ui, &g.counts, 0);
        }
        ui.weak(
            "Shannon entropy measures how spread out the fission source is (5 × 5 × 5 mesh on the bounding box). \
             It rises as the source spreads from the centre and flattens once the shape has settled: the \
             inactive generations (shaded) are thrown away for that reason.",
        );
    }

    fn run_panel(ui: &mut egui::Ui, it: &mut Iteration, link: Option<&McLink>, cfg: &mut KeffConfig, rung: Rung) {
        let editable = matches!(it.state, RunState::Idle | RunState::Done);
        ui.add_enabled_ui(editable, |ui| {
            settings_grid(ui, "cfg", cfg);
            if ui.button("Defaults").clicked() {
                if let Some(d) = rung.run_default() {
                    *cfg = d;
                }
            }
        });
        if it.pooled {
            ui.weak(crate::mc_demo::keff::POOL_TIP);
        }
        ui.horizontal(|ui| match it.state {
            RunState::Idle | RunState::Done => {
                if ui.button("▶ Run").clicked() {
                    if let Some(link) = link {
                        it.cfg = *cfg;
                        it.start(link);
                    }
                }
            }
            RunState::Running => {
                if ui.button("⏸ Pause").clicked() {
                    it.state = RunState::Paused;
                }
                if ui.button("■ Stop").clicked() {
                    it.done(rung);
                }
            }
            RunState::Paused => {
                if ui.button("▶ Resume").clicked() {
                    it.state = RunState::Running;
                    it.started_at = now_s() - it.elapsed;
                }
                if ui.button("■ Stop").clicked() {
                    it.done(rung);
                }
            }
        });
        ui.label(format!("{} of {} generations · {:.0} s", it.gens.len(), it.total_gens(), it.elapsed));
        if it.pooled && !it.pool_line.is_empty() {
            ui.weak(&it.pool_line);
        }
        match it.state {
            RunState::Running | RunState::Paused => {
                if let Some(l) = crate::mc_demo::keff::eta_line(it.cfg.n_particles, it.total_gens(), it.gens.len(), it.elapsed) {
                    ui.label(l);
                }
            }
            _ => {
                ui.weak(crate::mc_demo::keff::plan_line(cfg, it.measured_rate().or(it.rate)));
            }
        }
        ui.weak(if it.pooled {
            "On a pool of this tab's background workers: outram-mc-libs' `transport_csg::distributed`, which is \
             `outrammc::Model::run` on several threads bit for bit whatever the number of workers, on ENDF/B-VIII.0 processed at NJOY's \
             tolerance (\"What this is\", below)."
        } else {
            "Single-threaded, in this tab's background worker: outram-mc-libs' reference power iteration, one \
             generation at a time, on ENDF/B-VIII.0 processed at NJOY's tolerance (which iteration: \
             \"What this is\", below)."
        });
        if it.active_counts.tracked > 0 {
            ui.separator();
            ui.strong("Active generations: how neutrons ended");
            Self::counts_grid(ui, &it.active_counts, 0);
        }
        if it.state == RunState::Done {
            let (m, e) = it.result();
            ui.separator();
            ui.strong("Your result");
            ui.label(RichText::new(format!("k = {m:.5} ± {e:.5}  ({:+.0} ± {:.0} pcm from 1)", (m - 1.0) * 1e5, e * 1e5)).monospace());
            ui.weak(format!("{}.", crate::mc_demo::keff::build_stamp()));
            if let Some(r) = rung.reference() {
                if let Some((name, k, s)) = r.experiment {
                    ui.label(format!("Experiment ({name}): {k:.4} ± {s:.4}."));
                }
                if let Some(c) = r.code {
                    ui.label(format!("Reference code: {:.5} ± {:.5} ({:+.0} ± {:.0} pcm from 1), {}.", c.k, c.sem, (c.k - 1.0) * 1e5, c.sem * 1e5, c.label));
                }
                ui.label(format!("Recorded: {:.5} ± {:.5} ({:+.0} ± {:.0} pcm from 1), {}.", r.k, r.sem, (r.k - 1.0) * 1e5, r.sem * 1e5, r.label));
                let hist = (it.cfg.n_particles * it.cfg.n_active) as f64;
                let expect = r.sd_one_run * (r.histories_one_run / hist).sqrt();
                ui.weak(format!(
                    "Why your ± is wider: the record pools independent runs, so its ± is the spread of one run \
                     ({:.0} pcm at {:.0} active neutrons) divided by the square root of their number. One run of \
                     yours, {:.0} active neutrons, is expected to scatter by about {:.0} pcm around the true value.",
                    r.sd_one_run * 1e5,
                    r.histories_one_run,
                    hist,
                    expect * 1e5
                ));
            }
        }
    }
}

// ─── Main view ───────────────────────────────────────────────────────────────

/// The Run k_eff settings a link asks for: `particles`, `inactive`, `active`
/// and `seed` in the query replace `default`'s, each held to the range the
/// panel's own controls allow; anything absent or unreadable keeps the default.
fn run_cfg_from_query(default: KeffConfig, query: &[(String, String)]) -> KeffConfig {
    let get = |name: &str, lo: u64, hi: u64, d: u64| {
        crate::web_demo::platform::query_value(query, name).and_then(|v| v.parse::<u64>().ok()).map_or(d, |v| v.clamp(lo, hi))
    };
    let (gens, n) = (MAX_GENERATIONS as u64, MAX_PARTICLES as u64);
    let cfg = KeffConfig {
        n_particles: get("particles", 100, n, default.n_particles as u64) as usize,
        n_inactive: get("inactive", 1, gens, default.n_inactive as u64) as usize,
        n_active: get("active", MIN_ACTIVE as u64, gens, default.n_active as u64) as usize,
        seed: get("seed", 1, crate::mc_demo::keff::MAX_SEED, default.seed),
        ..default
    };
    // Inactive + active held to MAX_GENERATIONS (the active ones give way).
    clamp_to_caps(cfg, 1)
}

/// The run settings' controls (neutrons per generation, inactive and active
/// generations, seed), held to [`MAX_PARTICLES`] and to
/// [`MAX_GENERATIONS`] in all: each generation count may go up to what the
/// other leaves. GUI drawing code: no test (the caps it applies are
/// `keff::clamp_to_caps`, tested).
fn settings_grid(ui: &mut egui::Ui, id: &str, cfg: &mut KeffConfig) {
    egui::Grid::new(id).num_columns(2).show(ui, |ui| {
        ui.label("neutrons / generation");
        ui.add(egui::DragValue::new(&mut cfg.n_particles).range(100..=MAX_PARTICLES).speed(100));
        ui.end_row();
        ui.label("inactive generations");
        let hi = MAX_GENERATIONS - cfg.n_active.max(MIN_ACTIVE);
        ui.add(egui::DragValue::new(&mut cfg.n_inactive).range(1..=hi));
        ui.end_row();
        ui.label("active generations");
        let hi = MAX_GENERATIONS - cfg.n_inactive.min(MAX_GENERATIONS - MIN_ACTIVE);
        ui.add(egui::DragValue::new(&mut cfg.n_active).range(MIN_ACTIVE..=hi));
        ui.end_row();
        ui.label("seed");
        ui.add(egui::DragValue::new(&mut cfg.seed).range(1..=crate::mc_demo::keff::MAX_SEED));
        ui.end_row();
    });
    *cfg = clamp_to_caps(*cfg, 1);
}

/// Advance and draw one neutron-at-a-time view: the faded past tracks and
/// the current one up to its head. Shared by the live view and the recorded
/// tracks shown while a rung loads.
fn play_tracks(ui: &egui::Ui, painter: &egui::Painter, r: &mut Tracks, speed: f64, to_screen: impl Fn(f64, f64) -> Pos2 + Copy) {
    let dt = ui.input(|i| i.stable_dt).min(0.1) as f64;
    if r.running || r.single {
        match &mut r.current {
            Some(a) if !a.finished() => a.advance(dt, speed),
            Some(_) if r.single => r.single = false,
            _ if r.running => {
                r.start_next();
            }
            _ => {}
        }
        ui.ctx().request_repaint();
    }
    r.count_if_finished();
    let n = r.past.len();
    for (i, h) in r.past.iter().enumerate() {
        let alpha = (25.0 + 45.0 * (i + 1) as f32 / n.max(1) as f32) as u8;
        draw_track(painter, to_screen, h, None, alpha, false, None);
    }
    if let Some(a) = &r.current {
        let upto = if a.finished() { None } else { Some(a.head()) };
        let trail = r.trail_cm.map(|len| (a.cum.as_slice(), a.shown_cm.min(a.total()), len));
        draw_track(painter, to_screen, &a.hist, upto, 255, r.dots, trail);
    }
}

/// Run mode's entropy mesh is 5 x 5 x 5 on the bounding box: its ceiling
/// is `log2(125)` bits.
fn run_entropy_ceiling() -> f64 {
    (125f64).r_log2()
}

/// The experiment's band as the k plot's reference line.
fn experiment_refs(experiment: Option<(f64, f64)>) -> Vec<RefLine> {
    experiment
        .map(|(k, s)| RefLine { label: format!("experiment {k:.4} ± {s:.4}"), k, sigma: Some(s), colour: keffplot::REFERENCE_COLOUR })
        .into_iter()
        .collect()
}

impl McApp {
    fn canvas(&mut self, ui: &mut egui::Ui) {
        let (resp, full_painter) = ui.allocate_painter(ui.available_size(), Sense::hover());
        let full = resp.rect;
        let ink = bugis::Ink::of_ui(ui);
        full_painter.rect_filled(full, 0.0, ink.bg);
        let is_run = matches!(self.phase, Phase::Ready(Screen::Run(_)));
        let is_kinf = matches!(self.phase, Phase::Ready(Screen::Kinf(_)));
        // The σ(E) panel (gh:#549) beside the geometry on a wide screen,
        // under it on a narrow (portrait) one.
        let xs_on = self.xs_on && !self.xs.is_empty() && matches!(self.phase, Phase::Ready(Screen::Tracks(_)));
        // The layers view splits the same way: the bed beside its plot.
        let is_layers = matches!(self.phase, Phase::Ready(Screen::Layers(_)));
        let is_core = matches!(self.phase, Phase::Ready(Screen::Core(_)));
        let is_beds = matches!(self.phase, Phase::Ready(Screen::Beds(_)));
        let is_slice = is_layers || is_core || matches!(self.phase, Phase::Ready(Screen::Geometry(_)));
        // Run k_eff on a rung with tracks: the geometry and its neutrons fill
        // the main view, and k, entropy, the run's buttons and its console
        // sit in the bottom dock (maintainer 2026-10-25, the same dock as the
        // HTR-10 core's).
        let run_geo = is_run && self.run_tracks.is_some();
        // The HTR-10 core: the right dock (top and rod views, reference
        // graphs) on the whole height, then the bottom dock (k, entropy).
        let views_split: Option<Split> = is_core.then(|| self.views_dock.split(full));
        // Opened on a phone, the right dock covers the main view: nothing of
        // it is drawn (no bottom dock, no buttons) until it is hidden.
        let covered = views_split.is_some_and(|v| v.covers_main());
        let keff_split: Option<Split> = (!covered && (is_core || run_geo)).then(|| self.keff_dock.split(views_split.map_or(full, |v| v.main)));
        let (rect, xs_rect) = if let Some(k) = keff_split {
            (k.main, None)
        } else if let Some(v) = views_split.filter(|_| covered) {
            (v.main, None)
        } else if !(xs_on || is_layers) {
            (full, None)
        } else if full.width() >= 700.0 && full.width() > full.height() {
            let (a, b) = full.split_left_right_at_fraction(0.58);
            (a, Some(b.shrink2(Vec2::new(6.0, 8.0)).translate(Vec2::new(-2.0, 0.0))))
        } else {
            let (a, b) = full.split_top_bottom_at_fraction(0.55);
            (a, Some(b.shrink2(Vec2::new(8.0, 4.0))))
        };
        let painter = full_painter.with_clip_rect(rect);
        let geo_resp = ui.interact(rect, ui.id().with("geometry"), Sense::click_and_drag());
        // A rung's own demo splits the view itself (`walkdemo::split`); the
        // zoom buttons and scale bar belong to its picture.
        let is_walk = matches!(self.phase, Phase::Ready(Screen::Walk(_)));
        let zoom_rect = if is_walk { crate::mc_demo::walkdemo::split(full).0 } else { rect };
        if (!is_run || run_geo) && !is_kinf && !is_slice && !is_beds && !is_walk {
            self.view.handle_input(ui, &geo_resp);
            self.rung.draw(&painter, rect, &self.view);
        }

        let view = self.view;
        let to_screen = |x: f64, y: f64| view.to_screen(rect, x, y);
        let speed = self.speed_at_1ev;
        let rung = self.rung;
        match &mut self.phase {
            Phase::Loading(l) => {
                let title = "Simulation loading…";
                // Where the data are coming from (gh:#818), under the rung's
                // own note.
                let note = match (rung.loading_note(l.tier), l.sources.iter().any(Option::is_some)) {
                    (n, false) => n.map(str::to_string),
                    (None, true) => Some(format!("So far: {}.", Source::summarize(l.sources.iter().flatten()))),
                    (Some(n), true) => Some(format!("{n}\nSo far: {}.", Source::summarize(l.sources.iter().flatten()))),
                };
                match &mut self.recorded {
                    // Recorded tracks play over the geometry meanwhile
                    // (gh:#859); the card moves to the top to leave it clear.
                    Some(r) => {
                        play_tracks(ui, &painter, r, speed, to_screen);
                        painter.text(
                            rect.left_bottom() + Vec2::new(16.0, -40.0),
                            egui::Align2::LEFT_BOTTOM,
                            "recorded tracks, shipped with the page · live ones start when the data are ready",
                            egui::FontId::proportional(12.0),
                            ink.warn,
                        );
                        let band = Rect::from_min_max(rect.min, Pos2::new(rect.right(), (rect.top() + 240.0).min(rect.bottom())));
                        l.loading.card(&painter, band, title, note.as_deref());
                    }
                    None => l.loading.card(&painter, rect, title, note.as_deref()),
                }
            }
            Phase::Failed(e) => {
                painter.text(rect.center(), egui::Align2::CENTER_CENTER, format!("Failed: {e}"), egui::FontId::proportional(15.0), ink.error);
            }
            Phase::Ready(Screen::Tracks(r)) => {
                play_tracks(ui, &painter, r, speed, to_screen);
                painter.text(rect.left_bottom() + Vec2::new(16.0, -40.0), egui::Align2::LEFT_BOTTOM, "illustration: real histories, chained by hand", egui::FontId::proportional(12.0), ink.muted);
                if let Some(xr) = xs_rect {
                    // The marker rides the animated neutron; once it is
                    // absorbed it leaves both views and a cross marks where.
                    // The panel's collision strip draws its energy after
                    // each collision (gh:#906).
                    let marker = r.current.as_ref().and_then(xs::Marker::riding);
                    xs::draw(&full_painter, xr, &self.xs, &self.xs_shown, marker, 12.0);
                }
            }
            Phase::Ready(Screen::Generations(it)) => {
                for s in &it.sites {
                    painter.circle_filled(to_screen(s[0] as f64, s[1] as f64), 1.6, Color32::from_rgba_unmultiplied(255, 220, 90, 170));
                }
                let h = (rect.height() * 0.28).clamp(90.0, 180.0);
                let plot = Rect::from_min_max(Pos2::new(rect.left() + 12.0, rect.bottom() - h - 30.0), Pos2::new(rect.right() - 12.0, rect.bottom() - 30.0));
                keffplot::draw_entropy(&painter, plot, &it.points(), it.shape(), Some(run_entropy_ceiling()), 12.0);
                let label = match it.gens.last() {
                    Some(g) => format!("generation {} of {} · {} source neutrons shown (of {})", g.index + 1, it.total_gens(), it.sites.len(), it.cfg.n_particles),
                    None => format!("generation 0 · all {} neutrons start at the centre", it.cfg.n_particles),
                };
                painter.text(Pos2::new(rect.left() + 12.0, plot.top() - 6.0), egui::Align2::LEFT_BOTTOM, label, egui::FontId::proportional(12.0), ink.text);
            }
            Phase::Ready(Screen::Run(it)) => {
                let experiment = rung.reference().and_then(|r| r.experiment).map(|(_, k, s)| (k, s));
                // The picture shows only the geometry and its neutrons; what
                // they are, and the pool's state, go in the bottom panel
                // with the rest of the run's text (maintainer 2026-10-26).
                let drawn = self.run_tracks.as_mut().map(|t| {
                    play_tracks(ui, &painter, t, speed, to_screen);
                    match (it.state, it.pooled) {
                        (RunState::Idle, _) => "The run's neutrons are drawn on the picture once it starts.",
                        // The pool traces the first histories of every generation.
                        (_, true) => "Drawn: the run's own neutrons, the first 4 histories of each generation, counted in k.",
                        (_, false) => "Drawn: real histories born at this run's fission sites, extra, not counted in k.",
                    }
                });
                match keff_split {
                    // With a geometry: the plots and console in the bottom
                    // dock (its buttons are drawn after, in its header).
                    Some(k) => {
                        if let Some(body) = k.body {
                            Self::run_body(ui, body, &full_painter.with_clip_rect(body), it, &self.run_cfg, self.run_text, experiment, drawn);
                        }
                    }
                    // Without one, the run fills the view, below the row of
                    // buttons every demo keeps clear.
                    None => {
                        let action = Self::run_view(ui, full, &full_painter.with_clip_rect(full), it, &self.run_cfg, self.run_text, experiment, 52.0);
                        Self::apply_run_action(action, it, self.link.as_ref(), &self.run_cfg, self.run_tracks.as_mut(), rung);
                    }
                }
            }
            Phase::Ready(Screen::Kinf(k)) => {
                if let Some(p) = Self::kinf_view(ui, rect, &painter, k, &self.kinf_points, self.link.as_ref(), self.run_text) {
                    self.kinf_points.push(p);
                }
            }
            Phase::Ready(Screen::Geometry(sl)) => {
                Self::slice_view(ui, rect, &painter, &geo_resp, sl, self.link.as_ref());
                // The ladder, finger-sized, along the bottom of the main view.
                let n = sl.info.ladder.len();
                let bw = ((rect.width() - 20.0 - 6.0 * (n as f32 - 1.0)) / n as f32).min(110.0);
                let mut go = None;
                // A dark strip, so unselected (transparent) buttons read over the slice.
                let strip = Rect::from_min_max(Pos2::new(rect.left() + 4.0, rect.bottom() - 80.0), Pos2::new(rect.left() + 16.0 + n as f32 * (bw + 6.0), rect.bottom() - 36.0));
                painter.rect_filled(strip, 6.0, bugis::Ink::of_ui(ui).backing);
                for (i, p) in sl.info.ladder.iter().enumerate() {
                    // Above the scale bar.
                    let b = Rect::from_min_size(Pos2::new(rect.left() + 10.0 + i as f32 * (bw + 6.0), rect.bottom() - 76.0), Vec2::new(bw, 36.0));
                    if ui.put(b, egui::Button::selectable(i == sl.preset, RichText::new(p.label).size(13.0))).clicked() {
                        go = Some(i);
                    }
                }
                if let Some(i) = go {
                    sl.go(i);
                }
            }
            Phase::Ready(Screen::Beds(b)) => b.draw(ui, rect, &painter, &geo_resp),
            Phase::Ready(Screen::Core(v)) => {
                if let Some(c) = self.core.as_mut() {
                    // The whole core with its neutrons on the main view; the
                    // top and rod views and the records in the right dock;
                    // k and entropy in the bottom one.
                    if !covered {
                        c.canvas(ui, rect, &painter, &geo_resp, self.link.as_ref());
                    }
                    if let Some(body) = views_split.and_then(|d| d.body) {
                        v.dock(ui, body, &full_painter.with_clip_rect(body), c, self.link.as_ref(), self.run_text);
                    }
                    if let Some(body) = keff_split.and_then(|d| d.body) {
                        c.keff_body(ui, &full_painter.with_clip_rect(body), body, self.run_text, &v.curves);
                    }
                }
            }
            Phase::Ready(Screen::Layers(ly)) => {
                Self::slice_view(ui, rect, &painter, &geo_resp, &mut ly.slicer, self.link.as_ref());
                if let Some(pr) = xs_rect {
                    // The N slider on the main view (the panel is folded on a phone).
                    let row = Rect::from_min_size(pr.left_top() + Vec2::new(4.0, 2.0), Vec2::new(pr.width() - 8.0, 32.0));
                    ui.scope_builder(egui::UiBuilder::new().max_rect(row), |ui| {
                        ui.spacing_mut().slider_width = (row.width() - 120.0).max(80.0);
                        ui.spacing_mut().interact_size.y = 30.0;
                        ui.add(egui::Slider::new(&mut ly.n, ly.sweep.range.0..=ly.sweep.range.1).step_by(1.0).fixed_decimals(0).text(ly.sweep.param));
                    });
                    ly.slicer.param = ly.n;
                    // The selected row, short, so a phone shows it with the panel folded.
                    let mut y = row.bottom() + 4.0;
                    // Wrapped to the view's width (a phone is narrower than one
                    // row), newest curve first (a sweep lists superseded curves
                    // before the ones that replace them, #589), and only as many
                    // rows as leave the plot room to draw; the rest are in the
                    // panel.
                    let text = (self.run_text * 0.92).max(9.0);
                    let plot_needs = ly.sweep.curves.len() as f32 * text * 1.3 + text * 3.5 + 8.0 + 90.0;
                    let rows: Vec<String> = ly.sweep.details(ly.n).iter().rev().map(|d| d.split(';').next().unwrap_or("").to_string()).collect();
                    let mut shown = 0;
                    for d in &rows {
                        let g = full_painter.layout(d.clone(), egui::FontId::proportional(12.0), ink.text, pr.width() - 12.0);
                        let h = g.size().y;
                        if pr.bottom() - (y + h + 18.0) < plot_needs {
                            break;
                        }
                        full_painter.galley(Pos2::new(pr.left() + 6.0, y), g, ink.text);
                        y += h + 2.0;
                        shown += 1;
                    }
                    if shown < rows.len() {
                        full_painter.text(Pos2::new(pr.left() + 6.0, y), egui::Align2::LEFT_TOP, format!("+{} more at this N under Controls", rows.len() - shown), egui::FontId::proportional(11.0), ink.muted);
                        y += 16.0;
                    }
                    let plot = Rect::from_min_max(Pos2::new(pr.left(), y + 2.0), pr.right_bottom());
                    crate::mc_demo::sweep::draw(&full_painter, plot, &ly.sweep, ly.n, text);
                }
            }
            Phase::Ready(Screen::Walk(w)) => {
                let out = w.canvas(ui, rect, &painter, &geo_resp);
                send_walk(self.link.as_ref(), out);
            }
        }

        // The docks' toggles over their bodies, and in the bottom dock's
        // header the run's own buttons (it shows them folded too, so a run
        // starts and stops from the main view with every panel folded).
        if let Some(d) = views_split {
            self.views_dock.toggle(ui, &d);
        }
        if let Some(d) = keff_split {
            let row = self.keff_dock.toggle(ui, &d);
            let row = row.with_max_x(row.right() - 6.0);
            match &mut self.phase {
                Phase::Ready(Screen::Run(it)) => {
                    let action = Self::run_buttons(ui, row, it, &self.run_cfg);
                    Self::apply_run_action(action, it, self.link.as_ref(), &self.run_cfg, self.run_tracks.as_mut(), self.rung);
                }
                Phase::Ready(Screen::Core(_)) => {
                    if let Some(c) = self.core.as_mut() {
                        c.keff_buttons(ui, row);
                    }
                }
                _ => {}
            }
        }
        let (sview, sview_rect) = match &mut self.phase {
            Phase::Ready(Screen::Geometry(sl)) => (Some(&mut sl.view), rect),
            Phase::Ready(Screen::Layers(ly)) => (Some(&mut ly.slicer.view), rect),
            Phase::Ready(Screen::Beds(b)) => (Some(&mut b.view), rect),
            Phase::Ready(Screen::Walk(w)) => (Some(w.view_mut()), zoom_rect),
            Phase::Ready(Screen::Core(_)) => (self.core.as_mut().map(|c| &mut c.slicer.view), rect),
            _ => (None, rect),
        };
        if covered {
            return;
        }
        if let Some(v) = &sview {
            scale_bar(&painter, sview_rect, v);
        } else if (!is_run || run_geo) && !is_kinf {
            scale_bar(&painter, rect, &self.view);
        }
        if !self.hosted {
            self.panel.reopen_button(ui, full);
        }
        // + / − / Reset. In the k∞ plot, and in Run mode on a rung that draws
        // no neutrons, there is no geometry: they scale the text.
        if let Some(z) = zoom_buttons(ui, zoom_rect) {
            match ((is_run && !run_geo) || is_kinf, z) {
                (false, z) => match sview {
                    Some(v) => apply_zoom(v, zoom_rect, z),
                    None => apply_zoom(&mut self.view, rect, z),
                },
                (true, Zoom::In) => self.run_text = (self.run_text * 1.2).min(28.0),
                (true, Zoom::Out) => self.run_text = (self.run_text / 1.2).max(8.0),
                (true, Zoom::Reset) => self.run_text = 13.0,
            }
        }
    }

    /// A live slice: gestures, the newest image under the current view, a new
    /// raster asked for once the view settles, and its status.
    fn slice_view(ui: &mut egui::Ui, rect: Rect, painter: &egui::Painter, resp: &egui::Response, sl: &mut Slicer, link: Option<&McLink>) {
        sl.view.handle_input(ui, resp);
        if let (Some(req), Some(link)) = (sl.pump(rect), link) {
            link.send(Request::Raster(req));
        }
        sl.draw(painter, rect);
        if sl.busy() || !sl.settled() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
        }
        if sl.busy() {
            painter.text(rect.left_bottom() + Vec2::new(16.0, -88.0), egui::Align2::LEFT_BOTTOM, "slicing the assembled core in the worker…", egui::FontId::proportional(12.0), ui.visuals().warn_fg_color);
        }
    }

    /// The `k_inf` case's main view: the plot against the recorded curves,
    /// with the slider and Run / Stop on it (the panel is folded on a phone).
    /// Returns a point if the reader stopped a run here.
    fn kinf_view(ui: &mut egui::Ui, rect: Rect, painter: &egui::Painter, k: &mut KinfRun, done: &[KinfPoint], link: Option<&McLink>, text: f32) -> Option<KinfPoint> {
        let mut stopped = None;
        let top = rect.top() + 52.0;
        // Controls row: slider, then Run / Stop.
        let row = Rect::from_min_size(Pos2::new(rect.left() + 10.0, top), Vec2::new(rect.width() - 20.0, 36.0));
        let narrow = rect.width() < 560.0;
        let (srow, brow) = if narrow {
            (row, Rect::from_min_size(row.left_bottom() + Vec2::new(0.0, 6.0), Vec2::new(row.width().min(360.0), 36.0)))
        } else {
            let b = Rect::from_min_size(Pos2::new(row.right() - 230.0, row.top()), Vec2::new(230.0, 36.0));
            (row.with_max_x(b.left() - 10.0), b)
        };
        ui.scope_builder(egui::UiBuilder::new().max_rect(srow), |ui| {
            ui.spacing_mut().interact_size.y = 30.0;
            Self::kinf_slider(ui, k, (srow.width() - 150.0).max(80.0));
        });
        let label = match k.state {
            RunState::Running => format!("■ Stop · gen {}/{} · {:.0} s", k.gens.len(), k.cfg.n_inactive + k.cfg.n_active, k.elapsed),
            _ => match k.case.choices.iter().find(|c| c.0 == k.param) {
                Some((_, label)) => format!("▶ Run k∞, {label}"),
                None => format!("▶ Run k∞ at {:.3} {}", k.param, k.case.param.1),
            },
        };
        if ui.put(brow, egui::Button::new(RichText::new(label).size(15.0))).clicked() {
            if k.state == RunState::Running {
                stopped = k.finish(false);
            } else if let Some(link) = link {
                k.start(link);
            }
        }
        // The run's size and, measured on this device, how long it takes.
        let note = match (k.state, k.gens.last()) {
            (RunState::Running, Some(g)) => crate::mc_demo::keff::eta_line(k.cfg.n_particles, g.total, k.gens.len(), k.elapsed),
            (RunState::Running, None) => None,
            _ => Some(crate::mc_demo::keff::plan_line(&k.cfg, k.rate)),
        };
        let mut top = brow.bottom() + 10.0;
        if let Some(note) = note {
            let colour = if note.starts_with('⚠') { ui.visuals().warn_fg_color } else { bugis::Ink::of_ui(ui).muted };
            let galley = painter.layout(note, egui::FontId::proportional(12.0), colour, row.width());
            let h = galley.size().y;
            painter.galley(Pos2::new(row.left(), brow.bottom() + 4.0), galley, colour);
            top = brow.bottom() + 4.0 + h + 6.0;
        }
        let plot = Rect::from_min_max(Pos2::new(rect.left() + 10.0, top), Pos2::new(rect.right() - 10.0, rect.bottom() - 10.0));
        draw_kinf(painter, plot, k, done, text);
        stopped
    }

    /// Run k_eff's main view: the two plots, then the console, scrolling,
    /// with Run / Pause / Resume / Stop on it (the panel is folded on a
    /// phone), and under them the run's estimated time on this device.
    /// `next` is the settings the next Run will use. GUI drawing code: no
    /// test (the estimate's text is `keff::eta_line` / `plan_line`, tested).
    #[allow(clippy::too_many_arguments)]
    /// Run k_eff with no geometry to show: the button row along the top of
    /// `rect`, then the note, the plots and the console.
    fn run_view(ui: &mut egui::Ui, rect: Rect, painter: &egui::Painter, it: &Iteration, next: &KeffConfig, text: f32, experiment: Option<(f64, f64)>, top_pad: f32) -> RunAction {
        let row = Rect::from_min_size(Pos2::new(rect.left() + 10.0, rect.top() + top_pad), Vec2::new(rect.width() - 20.0, 36.0));
        let action = Self::run_buttons(ui, row, it, next);
        Self::run_body(ui, rect.with_min_y(row.bottom() + 4.0), painter, it, next, text, experiment, None);
        action
    }

    /// Do what a run button asked.
    fn apply_run_action(action: RunAction, it: &mut Iteration, link: Option<&McLink>, next: &KeffConfig, tracks: Option<&mut Tracks>, rung: Rung) {
        match action {
            RunAction::Start => {
                if let Some(link) = link {
                    it.cfg = *next;
                    it.start(link);
                    if let Some(t) = tracks {
                        *t = Tracks::for_run(t.keep > 0);
                    }
                }
            }
            RunAction::Pause => it.state = RunState::Paused,
            RunAction::Resume => {
                it.state = RunState::Running;
                it.started_at = now_s() - it.elapsed;
            }
            RunAction::Stop => it.done(rung),
            RunAction::None => {}
        }
    }

    /// The run's one action button (Run / Pause / Resume / Run again), with
    /// Stop beside it while a run is going: a phone's panel is folded, so the
    /// run must be startable and stoppable from the main view. In `row`,
    /// which is the bottom dock's header beside its toggle when there is a
    /// geometry.
    fn run_buttons(ui: &mut egui::Ui, row: Rect, it: &Iteration, next: &KeffConfig) -> RunAction {
        let mut action = RunAction::None;
        let h = row.height().min(44.0);
        let narrow = row.width() < 300.0;
        let (label, act) = match it.state {
            RunState::Idle if narrow => ("▶ Run k_eff".to_string(), RunAction::Start),
            RunState::Idle => (format!("▶ Run k_eff  ({} × [{} + {}])", next.n_particles, next.n_inactive, next.n_active), RunAction::Start),
            RunState::Done => ("▶ Run again".to_string(), RunAction::Start),
            RunState::Running if narrow => (format!("⏸ {}/{}", it.gens.len(), it.total_gens()), RunAction::Pause),
            RunState::Running => (format!("⏸ Pause · gen {}/{} · {:.0} s", it.gens.len(), it.total_gens(), it.elapsed), RunAction::Pause),
            RunState::Paused => ("▶ Resume".to_string(), RunAction::Resume),
        };
        let going = matches!(it.state, RunState::Running | RunState::Paused);
        let stop_w = if going { 76.0 } else { 0.0 };
        let bw = (row.width() - stop_w).clamp(60.0, 360.0);
        if ui.put(Rect::from_min_size(row.min, Vec2::new(bw, h)), egui::Button::new(RichText::new(label).size(15.0))).clicked() {
            action = act;
        }
        if going && ui.put(Rect::from_min_size(row.min + Vec2::new(bw + 6.0, 0.0), Vec2::new(stop_w - 6.0, h)), egui::Button::new(RichText::new("■ Stop").size(15.0))).clicked() {
            action = RunAction::Stop;
        }
        action
    }

    /// The run's status (the worker pool, what the drawn neutrons are), the
    /// k and entropy plots, the `openmc.run()`-style console and the size
    /// and timing note, in `rect` laid out as every k_eff run's bottom panel
    /// is (`keffplot::body_layout`, maintainer 2026-10-26: all text in the
    /// bottom panel, consistent for every k_eff simulation).
    fn run_body(ui: &mut egui::Ui, rect: Rect, painter: &egui::Painter, it: &Iteration, next: &KeffConfig, text: f32, experiment: Option<(f64, f64)>, drawn: Option<&str>) {
        let going = matches!(it.state, RunState::Running | RunState::Paused);
        let (plots, pane, strip) = keffplot::body_layout(rect.shrink2(Vec2::new(10.0, 4.0)));
        let note = if going {
            crate::mc_demo::keff::eta_line(it.cfg.n_particles, it.total_gens(), it.gens.len(), it.elapsed).unwrap_or_else(|| "Timing the first generation…".to_string())
        } else {
            crate::mc_demo::keff::plan_line(next, it.measured_rate().or(it.rate))
        };
        let colour = if note.starts_with('⚠') { keffplot::AMBER } else { bugis::Ink::of_ui(ui).muted };
        keffplot::draw_strip(painter, strip, note, colour, 13.0);
        keffplot::draw_pair(painter, plots, &it.points(), it.shape(), &experiment_refs(experiment), Some(run_entropy_ceiling()), 12.0);
        let mut status: Vec<keffplot::StatusLine> = Vec::new();
        if it.pooled && !it.pool_line.is_empty() {
            status.push((it.pool_line.clone(), bugis::Ink::of_ui(ui).ok));
        }
        if let Some(d) = drawn {
            status.push((d.to_string(), bugis::Ink::of_ui(ui).muted));
        }
        keffplot::draw_text_pane(ui, painter, pane, &status, &it.lines, "openmc.run()-style output appears here", text, "run-console");
    }
}

/// `k_inf` against the parameter: the recorded curves in the workspace's
/// plotting convention (ours dotted, a reference code dashed, recorded points
/// as markers with ±1σ bars), the reader's finished runs as filled markers
/// (hollow if stopped early), the running mean ± σ of the run in progress,
/// the marked values and the slider's position.
fn draw_kinf(painter: &egui::Painter, rect: Rect, k: &KinfRun, done: &[KinfPoint], text: f32) {
    let f = egui::FontId::proportional(text);
    let small = egui::FontId::proportional((text * 0.85).max(8.0));
    let ink = bugis::Ink::of_ctx(painter.ctx());
    let grey = ink.muted;
    painter.rect_filled(rect, 4.0, ink.card);
    painter.text(rect.left_top() + Vec2::new(8.0, 5.0), egui::Align2::LEFT_TOP, k.case.title, f.clone(), ink.text);
    let ours = ink.accent(0);
    let reference = ink.text;
    let mine = ink.accent(5);
    let live = ink.accent(4);
    // Ranges: the case's parameter range; k from the curves and the runs.
    let categorical = !k.case.choices.is_empty();
    let (x0, x1) = if categorical { (k.case.range.0 - 0.6, k.case.range.1 + 0.6) } else { (k.case.range.0 - 0.05, k.case.range.1 + 0.05) };
    let (mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut see = |v: f64| {
        if v.is_finite() {
            y0 = y0.min(v);
            y1 = y1.max(v);
        }
    };
    k.case.curves.iter().flat_map(|c| &c.points).for_each(|p| see(p.1));
    done.iter().for_each(|p| see(p.mean));
    if let Some(g) = k.gens.last() {
        see(g.mean);
    }
    if !y0.is_finite() {
        (y0, y1) = (0.0, 1.5);
    }
    let pad = 0.06 * (y1 - y0).max(0.05);
    let (y0, y1) = (y0 - pad, y1 + pad);
    let legend_lines = k.case.curves.len() + 2;
    let legend_h = legend_lines as f32 * text * 1.3 + 8.0;
    let plot = Rect::from_min_max(rect.left_top() + Vec2::new(text * 3.4, text * 1.8 + 8.0), rect.right_bottom() - Vec2::new(10.0, text * 1.7 + legend_h));
    if plot.height() < 40.0 {
        return;
    }
    let p = |x: f64, y: f64| {
        Pos2::new(
            plot.left() + ((x - x0) / (x1 - x0)) as f32 * plot.width(),
            plot.bottom() - ((y - y0) / (y1 - y0)) as f32 * plot.height(),
        )
    };
    let gridc = ink.grid;
    // Ticks at least ~48 px apart; a categorical case labels its cases.
    let px_per = plot.width() as f64 / (x1 - x0);
    let xstep = [0.25, 0.5, 1.0].into_iter().find(|s| s * px_per >= 48.0).unwrap_or(1.0);
    for &(v, label) in &k.case.choices {
        painter.text(Pos2::new(p(v, y0).x, plot.bottom() + 2.0), egui::Align2::CENTER_TOP, label, small.clone(), grey);
    }
    let mut x = if categorical { f64::INFINITY } else { (x0 / xstep).ceil() * xstep };
    while x <= x1 {
        let a = p(x, y0);
        painter.line_segment([a, Pos2::new(a.x, plot.top())], Stroke::new(1.0, gridc));
        painter.text(Pos2::new(a.x, plot.bottom() + 2.0), egui::Align2::CENTER_TOP, format!("{x:.2}"), small.clone(), grey);
        x += xstep;
    }
    let ystep = if y1 - y0 > 0.5 { 0.1 } else { 0.05 };
    let mut y = (y0 / ystep).ceil() * ystep;
    while y <= y1 {
        let a = p(x0, y);
        painter.line_segment([a, Pos2::new(plot.right(), a.y)], Stroke::new(1.0, gridc));
        painter.text(Pos2::new(plot.left() - 3.0, a.y), egui::Align2::RIGHT_CENTER, format!("{y:.2}"), small.clone(), grey);
        y += ystep;
    }
    if !categorical {
        painter.text(Pos2::new(plot.right(), plot.bottom() + text * 1.15 + 2.0), egui::Align2::RIGHT_TOP, format!("{} ({})", k.case.param.0, k.case.param.1), small.clone(), grey);
    }
    painter.text(Pos2::new(plot.left() + 4.0, plot.top() + 2.0), egui::Align2::LEFT_TOP, "k∞", small.clone(), grey);
    let clip = painter.with_clip_rect(plot.expand(4.0));
    for (v, name) in &k.case.marks {
        let a = p(*v, y1);
        clip.extend(egui::Shape::dashed_line(&[a, p(*v, y0)], Stroke::new(1.0, ink.accent(3)), 4.0, 4.0));
        clip.text(a + Vec2::new(3.0, 2.0), egui::Align2::LEFT_TOP, *name, small.clone(), ink.accent(3));
    }
    // The slider's position.
    let s = p(k.param, y1);
    clip.line_segment([s, p(k.param, y0)], Stroke::new(1.0, live.gamma_multiply(0.5)));
    for c in &k.case.curves {
        let col = if c.style == LineStyle::Reference { reference } else { ours };
        let pts: Vec<Pos2> = c.points.iter().map(|q| p(q.0, q.1)).collect();
        match c.style {
            // Separate cases are not joined by a line.
            _ if categorical => {}
            LineStyle::Published => {
                clip.add(egui::Shape::line(pts.clone(), Stroke::new(1.5, col)));
            }
            LineStyle::Ours => clip.extend(egui::Shape::dotted_line(&pts, col, 5.0, 1.3)),
            LineStyle::Reference => clip.extend(egui::Shape::dashed_line(&pts, Stroke::new(1.3, col), 7.0, 5.0)),
        }
        for q in &c.points {
            let a = p(q.0, q.1);
            clip.line_segment([p(q.0, q.1 - q.2), p(q.0, q.1 + q.2)], Stroke::new(1.0, col));
            if c.style == LineStyle::Reference {
                clip.rect_stroke(Rect::from_center_size(a, Vec2::splat(6.0)), 0.0, Stroke::new(1.2, col), StrokeKind::Middle);
            } else {
                clip.circle_stroke(a, 3.0, Stroke::new(1.2, col));
            }
        }
    }
    let bar = |y: f64, e: f64, x: f64, col: Color32| {
        clip.line_segment([p(x, y - e), p(x, y + e)], Stroke::new(2.0, col));
        for yy in [y - e, y + e] {
            let a = p(x, yy);
            clip.line_segment([a - Vec2::new(4.0, 0.0), a + Vec2::new(4.0, 0.0)], Stroke::new(2.0, col));
        }
    };
    for d in done {
        bar(d.mean, d.sem, d.param, mine);
        if d.complete {
            clip.circle_filled(p(d.param, d.mean), 4.5, mine);
        } else {
            clip.circle_stroke(p(d.param, d.mean), 4.5, Stroke::new(1.5, mine));
        }
    }
    if k.state == RunState::Running {
        if let Some(g) = k.gens.last() {
            if g.sem.is_finite() {
                bar(g.mean, g.sem, g.param, live);
                clip.circle_filled(p(g.param, g.mean), 5.0, live);
            } else {
                // Inactive generations: this generation's k, faint.
                clip.circle_stroke(p(g.param, g.k.clamp(y0, y1)), 5.0, Stroke::new(1.5, live.gamma_multiply(0.6)));
            }
        }
    }
    // With two cases, the reader's own difference between them.
    if categorical && k.case.choices.len() == 2 {
        let last = |v: f64| done.iter().rev().find(|d| d.param == v && d.complete);
        if let (Some(a), Some(b)) = (last(k.case.choices[0].0), last(k.case.choices[1].0)) {
            let (d, e) = ((a.mean - b.mean) * 1e5, (a.sem * a.sem + b.sem * b.sem).sqrt() * 1e5);
            painter.text(
                Pos2::new(plot.left() + 6.0, plot.top() + text * 1.3),
                egui::Align2::LEFT_TOP,
                format!("your runs: {} − {} = {d:+.0} ± {e:.0} pcm", k.case.choices[0].1, k.case.choices[1].1),
                egui::FontId::proportional(text),
                mine,
            );
        }
    }
    // Legend under the axis.
    let mut ly = plot.bottom() + text * 1.7 + 8.0;
    let mut line = |draw: &dyn Fn(Pos2), label: &str| {
        let a = Pos2::new(rect.left() + 12.0, ly + text * 0.55);
        draw(a);
        painter.text(a + Vec2::new(30.0, 0.0), egui::Align2::LEFT_CENTER, label, small.clone(), ink.text);
        ly += text * 1.3;
    };
    for c in &k.case.curves {
        let col = if c.style == LineStyle::Reference { reference } else { ours };
        let style = c.style;
        line(
            &|a: Pos2| {
                let seg = [a, a + Vec2::new(24.0, 0.0)];
                match style {
                    LineStyle::Published => {
                        painter.line_segment(seg, Stroke::new(1.5, col));
                    }
                    LineStyle::Ours => painter.extend(egui::Shape::dotted_line(&seg, col, 5.0, 1.3)),
                    LineStyle::Reference => painter.extend(egui::Shape::dashed_line(&seg, Stroke::new(1.3, col), 7.0, 5.0)),
                }
            },
            &c.label,
        );
    }
    line(&|a: Pos2| { painter.circle_filled(a + Vec2::new(12.0, 0.0), 4.5, mine); }, "your runs (hollow: stopped early), ± 1σ");
    line(&|a: Pos2| { painter.circle_filled(a + Vec2::new(12.0, 0.0), 5.0, live); }, "the run in progress, mean ± σ");
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// gh:#876 item 4: on every rung with several Watch views the tab row is
    /// drawn whatever the phase (it no longer depends on it), so every view
    /// is one tap from every other, the current one included in the row; the
    /// whole-core and k∞ tabs say what differs; and no label claims "low
    /// statistics" (item 5).
    #[test]
    fn every_watch_view_is_one_tap_from_every_other() {
        let htr10 = watch_views(Rung::Htr10);
        assert!(htr10.contains(&WatchView::Core) && htr10.contains(&WatchView::Kinf), "{htr10:?}");
        for rung in crate::mc_demo::table::ALL {
            let views = watch_views(*rung);
            let kinf = rung.kinf_case().map_or("k∞", |c| c.tab);
            let labels: Vec<String> = views.iter().map(|&v| view_label(v, kinf)).collect();
            for (i, a) in labels.iter().enumerate() {
                assert!(!a.to_lowercase().contains("low statistics"), "{a}");
                assert!(labels[i + 1..].iter().all(|b| b != a), "{}: two tabs read {a}", rung.info().name);
            }
            for &now in &views {
                let shown = picker_shows(Mode::Watch, now, &views);
                assert_eq!(shown, (views.len() > 1).then_some(now), "{}", rung.info().name);
            }
            assert_eq!(picker_shows(Mode::Run, views[0], &views), None);
        }
        assert_eq!(view_label(WatchView::Core, "Fuel zone only: k∞"), "Whole core: layers, rods, live k_eff");
        assert_eq!(Rung::Htr10.kinf_case().map(|c| c.tab), Some("Fuel zone only: k∞"));
    }

    /// The bed N and the control rods are set in ONE tab (maintainer
    /// 2026-10-25): there is no separate rods tab, and an old `?view=rods`
    /// link opens the whole core, where the rods now are.
    #[test]
    fn layers_and_rods_share_the_whole_core_tab() {
        let htr10 = watch_views(Rung::Htr10);
        assert_eq!(htr10.iter().filter(|&&v| v == WatchView::Core).count(), 1, "{htr10:?}");
        assert_eq!(WatchView::parse("rods"), Some(WatchView::Core));
        assert_eq!(WatchView::parse("core"), Some(WatchView::Core));
    }

    /// gh:#876 item 2: with a run going or paused, a tap elsewhere is held
    /// and "Keep running" leaves the run untouched; "Cancel run and switch"
    /// releases the tap; with nothing running there is no dialog.
    #[test]
    fn a_running_k_eff_is_not_cancelled_without_confirmation() {
        let cfg = KeffConfig { n_particles: 100, n_inactive: 2, n_active: 3, seed: 1, point_source: false, want_sites: false };
        let to = Target { rung: Rung::Jemima, mode: Mode::Watch, view: WatchView::Neutrons };
        for (state, busy) in [(RunState::Idle, false), (RunState::Running, true), (RunState::Paused, true), (RunState::Done, false)] {
            let mut it = Iteration::pooled(cfg);
            it.state = state;
            assert_eq!(run_in_progress(&Phase::Ready(Screen::Run(it))), busy, "{state:?}");
            let mut it = Iteration::pooled(cfg);
            it.state = state;
            assert_eq!(run_in_progress(&Phase::Ready(Screen::Generations(it))), busy, "{state:?}");
        }
        assert!(!run_in_progress(&Phase::Loading(LoadState::new(Rung::Godiva, Tier::Exact))));
        assert!(!run_in_progress(&Phase::Ready(Screen::Core(crate::mc_demo::htr10::rods::RodsView::new(crate::mc_demo::table::Rung::Htr10.raster_info().expect("htr10 draws"), 0, None)))));

        let mut g = SwitchGuard::default();
        assert_eq!(g.request(to, false), Some(to), "nothing running: switch at once");
        assert_eq!(g.pending, None);
        assert_eq!(g.request(to, true), None, "a run going: held");
        assert_eq!(g.pending, Some(to));
        g.keep();
        assert_eq!((g.pending, g.confirm()), (None, None), "Keep running forgets the tap");
        assert_eq!(g.request(to, true), None);
        assert_eq!(g.confirm(), Some(to), "Cancel run and switch releases it");
        assert_eq!(g.pending, None);
    }

    /// A link's `?particles=&inactive=&active=&seed=` preset the Run k_eff
    /// settings, inside the panel's ranges; the rest keep the rung's default.
    #[test]
    fn a_link_presets_the_run_settings() {
        let d = KeffConfig { n_particles: 5000, n_inactive: 40, n_active: 120, seed: 1, point_source: false, want_sites: false };
        let q = |s: &[(&str, &str)]| s.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        assert_eq!(run_cfg_from_query(d, &q(&[])), d);
        let c = run_cfg_from_query(d, &q(&[("particles", "2000"), ("inactive", "30"), ("active", "60"), ("seed", "7")]));
        assert_eq!((c.n_particles, c.n_inactive, c.n_active, c.seed), (2000, 30, 60, 7));
        let c = run_cfg_from_query(d, &q(&[("particles", "9999999"), ("inactive", "0"), ("active", "x")]));
        assert_eq!((c.n_particles, c.n_inactive, c.n_active, c.seed), (100_000, 1, 120, 1));
        // The 2026-10-15 caps: 100 000 neutrons, 5000 generations in all.
        let c = run_cfg_from_query(d, &q(&[("particles", "100000"), ("inactive", "1000"), ("active", "4000")]));
        assert_eq!((c.n_particles, c.n_inactive, c.n_active), (100_000, 1000, 4000));
        let c = run_cfg_from_query(d, &q(&[("inactive", "4000"), ("active", "4000")]));
        assert_eq!((c.n_inactive, c.n_active), (4000, 1000), "the active generations give way");
    }

    /// A run followed by the page: what arrives before the engine says the
    /// run started (the generation in flight when the last run was stopped)
    /// is dropped, Stop ends a running run at once and a generation arriving
    /// after it is dropped too, and the rate the run measured carries over
    /// to the next run's estimate.
    #[test]
    fn a_stopped_run_drops_its_late_generation() {
        let link = McLink::default();
        let cfg = KeffConfig { n_particles: 1000, n_inactive: 1, n_active: 3, seed: 1, point_source: false, want_sites: false };
        let gen = |index: usize| Generation {
            report: GenerationReport { index, active: index >= 1, k: 1.0, entropy: None, k_mean: None, bank_size: 1000, production: 1000.0, counts: HistoryCounts::default() },
            sites: Vec::new(),
        };
        let mut it = Iteration::new(cfg, 0.0);
        it.start(&link);
        it.receive(gen(7));
        it.engine_done(Rung::Godiva);
        assert!(it.gens.is_empty() && it.state == RunState::Running, "the replaced run's tail is dropped");
        it.started(Vec::new());
        it.receive(gen(0));
        it.receive(gen(1));
        assert_eq!(it.gens.len(), 2);
        it.elapsed = 4.0;
        assert_eq!(it.measured_rate(), Some(500.0));
        it.state = RunState::Running;
        it.started_at = now_s() - 4.0;
        it.done(Rung::Godiva);
        assert_eq!(it.state, RunState::Done);
        it.receive(gen(2));
        assert_eq!(it.gens.len(), 2, "a generation arriving after Stop is dropped");
        it.start(&link);
        assert!(it.gens.is_empty() && it.rate.is_some_and(|r| r > 0.0), "the measured rate is kept for the estimate");
    }

    /// gh:#876 item 5: Pause stops asking for generations, keeps one that
    /// was already asked for, and Resume goes on; the finished point carries
    /// its settings. A link to a run's settings presets them exactly, the
    /// HTR-10 records' seed 20 260 917 included (it was clamped to 10⁶), and
    /// every k∞ case offers its record's settings.
    #[test]
    fn a_kinf_run_pauses_and_its_settings_round_trip_through_a_link() {
        let case = Rung::Lct008.kinf_case().expect("lct008 has a k_inf case");
        let link = McLink::default();
        let mut k = KinfRun::new(case);
        k.cfg.n_inactive = 1;
        k.cfg.n_active = 2;
        k.start(&link);
        let p = k.running_param;
        let g = |index: usize| KinfGeneration { param: p, index, total: 3, active: index >= 1, k: 1.0, mean: 1.0, sem: 0.01 };
        k.set_paused(true);
        assert_eq!(k.state, RunState::Paused);
        k.receive(g(0));
        assert_eq!((k.gens.len(), k.waiting), (1, false), "the generation in flight still counts");
        k.pump(&link);
        assert!(!k.waiting, "a paused run asks for nothing");
        k.set_paused(false);
        assert_eq!(k.state, RunState::Running);
        k.pump(&link);
        assert!(k.waiting, "resumed: the next generation is asked for");
        k.receive(g(1));
        k.receive(g(2));
        let point = k.engine_done().expect("finished");
        assert_eq!(point.cfg, k.cfg);
        assert_eq!(crate::mc_demo::keff::settings_line(&point.cfg), format!("{} × [1 + 2], seed {}", k.cfg.n_particles, k.cfg.seed));

        let record = crate::mc_demo::htr10::core::RECORD_RUN;
        let url = crate::mc_demo::keff::settings_link("https://x/demos/mc/", "htr10", "watch", Some("core"), &record);
        assert_eq!(url, "https://x/demos/mc/?rung=htr10&mode=watch&view=core&particles=10000&inactive=5&active=135&seed=20260917");
        let query: Vec<(String, String)> = url.split_once('?').unwrap().1.split('&').map(|kv| {
            let (a, b) = kv.split_once('=').unwrap();
            (a.to_string(), b.to_string())
        }).collect();
        assert_eq!(run_cfg_from_query(crate::mc_demo::htr10::core::DEFAULT_RUN, &query), record);
        for rung in [Rung::Htr10, Rung::Lct008, Rung::DhShort] {
            let c = rung.kinf_case().expect("a k_inf case");
            assert!(c.record_cfg.n_particles >= c.cfg.n_particles, "{}: the record is the larger run", rung.info().name);
        }
    }

    /// The `k_inf` case ignores a generation out of order and a `KinfDone`
    /// that is not about its own last generation.
    #[test]
    fn the_kinf_run_ignores_a_replaced_runs_tail() {
        let case = Rung::Lct008.kinf_case().expect("lct008 has a k_inf case");
        let link = McLink::default();
        let mut k = KinfRun::new(case);
        k.cfg.n_inactive = 1;
        k.cfg.n_active = 2;
        k.start(&link);
        let p = k.running_param;
        let g = |index: usize, total: usize| KinfGeneration { param: p, index, total, active: index >= 1, k: 1.0, mean: 1.0, sem: 0.01 };
        let (stale, first) = (g(5, 50), g(0, 3));
        k.receive(stale);
        assert!(k.gens.is_empty());
        assert!(k.engine_done().is_none() && k.state == RunState::Running, "a KinfDone of another run does not end this one");
        k.receive(first);
        assert_eq!(k.gens.len(), 1);
        let (second, third) = (g(1, 3), g(2, 3));
        k.receive(second);
        k.receive(third);
        assert!(k.engine_done().is_some() && k.state == RunState::Done);
        assert!(k.rate.is_some());
    }

    /// The recorded tracks a benchmark rung ships (gh:#859) play only in the
    /// view they illustrate, and round and round: asking for the next
    /// history past the end of the file starts the file again.
    #[test]
    fn recorded_tracks_play_in_a_loop_while_a_rung_loads() {
        assert!(McApp::recorded_player(Rung::Jemima, Mode::Run, WatchView::Neutrons).is_none());
        assert!(McApp::recorded_player(Rung::Jemima, Mode::Watch, WatchView::Generations).is_none());
        assert!(McApp::recorded_player(Rung::Triso, Mode::Watch, WatchView::Neutrons).is_none(), "triso ships no tracks");
        let mut t = McApp::recorded_player(Rung::Jemima, Mode::Watch, WatchView::Neutrons).expect("jemima ships tracks");
        let n = t.replay.len();
        assert!(n >= 30 && t.queue.len() == n && t.running && t.outstanding == 0);
        let first = t.queue[0].index;
        for _ in 0..n {
            assert!(t.start_next());
        }
        assert!(t.queue.is_empty());
        assert!(t.start_next(), "the file starts again");
        assert_eq!(t.current.as_ref().map(|a| a.hist.index), Some(first));
        assert_eq!(t.queue.len(), n - 1);
    }
}
