# AGENTS.md — bugis

**BUGIS — Browser-based User Graphics Interaction System.**
The workspace's home for colour theming in general (maintainer, 2026-11-02),
starting with the shared Gruvbox egui theme, and **the central GUI crate**
(maintainer, 2026-11-02: "the gui portions, eg widget library and such, should
then live in bugis too"; the plan is gh:#1112). The workspace root `CLAUDE.md`
binds here in full.

## Rules

- **Every egui simulator in the workspace takes its theme from here**
  (maintainer, 2026-11-02): Gruvbox Dark by default, `bugis::selector` in the
  side panel. A new simulator calls `bugis::Theme::default().apply(ctx)` at
  start-up. Do not add a second copy of the palette or of `gruvbox_visuals`
  anywhere; extend this crate instead.
- **`no_std` + `alloc` core, AGPL-3.0-only** (maintainer, 2026-11-02).
  Anything needing `std` or egui goes behind a feature (`egui`, on by
  default). Check with `cargo build --release -p bugis --no-default-features`.
- **`egui` only, never `eframe`**, so any crate can depend on it without a
  windowing stack (Android and wasm32 stay clean).
- ~~**Never depend on a physics crate** (tampines, nee_soon, …): bugis holds
  the physics-agnostic GUI; adapters from physics types stay with the physics
  consumer (gh:#1112).~~ **CHANGED 2026-11-02 (maintainer: "Integrate them,
  I'm ok with dependencies"):** the whole widget library moves here, including
  the widgets that read `tampines` / `nee_soon` state. Those physics crates are
  **optional dependencies behind their own features** (std), so the no_std
  core and the plain `egui` feature stay physics-free. **CORRECTED 2026-11-05
  (maintainers: "bugis should be standalone"; "widget art can live in bugis, the combination of logic and art can live inside the digital twin engine"):** the widget library is split.
  The **art** (drawing from plain numbers) stays here behind `widgets`; every
  widget that holds a physics component (`PipeVisual`, `CondenserVisual`,
  `CoolingTowerVisual`, `HeatExchangerVisual`, `PumpVisual`,
  `SteamGeneratorVisual`, `TurbineVisual`, `ValveVisual`,
  `ReactorVesselVisual`, `PipeComponent`) moved to
  `outram_park_digital_twin_engine::components` and draws through the art type
  of the same stem here (`PipeArt`, `CondenserArt`, ...). Every physics
  dependency went with them. `cargo publish` resolves optional and dev dependencies too, and
  the physics crates dev-depend on bugis for their GUI examples' theme, so
  those optional edges were publish-time cycles. **bugis depends on no
  workspace crate except `petir`** (bottom of the graph); keep it that way,
  dev-dependencies included.
- **Moved modules (gh:#1112, 2026-11-02) keep their own rules here.**
  `animation` (feature `animation`), `ascii` (feature `ascii`), the widget
  library `components` (feature `widgets`; since 2026-11-05 the art only, see
  above) and `app_scaffold` (feature `app_scaffold`) came from
  `outram-park-digital-twin-engine`, which re-exports each at its old path.
  The engine `CLAUDE.md`'s rules move with them and bind here: **animation is
  derived from physics state, never hardcoded** (HARD RULE); **tracer state
  is application-owned** (a widget never owns its `TracerTrain`); **keep
  `animation` egui-free** (it is the Android-building module:
  `cargo check --release -p bugis --no-default-features --features animation
  --target aarch64-linux-android`); **enum dispatch, never trait objects**;
  scalar-backed widgets are not placeholders. The engine's kovan review
  records for these folders stay at the old paths.
- **`web_demo` (feature `web_demo`) came from `dhoby-ghaut`** (gh:#1112),
  which re-exports it as `dhoby_ghaut::web_demo`. The mobile-first and
  no-lagging HARD RULES bind it
  (`docs/claude-md/mobile-first-tutorials-and-demos.md`), and so does
  dhoby-ghaut's "how a new track app plugs in" guide. Its wasm-bindgen family
  sits in the `cfg(target_arch = "wasm32")` table, so it is a no-op on native
  targets.
- **Every moved module needs `std`**: the crate is
  `#![cfg_attr(not(feature = "std"), no_std)]`, and each moved feature
  implies `std`. Nothing std goes into the core modules.
- **Only Gruvbox Dark and Gruvbox Light** (GitHub issue #30: "only gruvbox
  light and dark work"). Add a theme only when the maintainer asks.

## GUI style guide: BUGIS is the central GUI library (HARD RULE)

**Maintainer, 2026-12-16:** "the style guide should be hardcoded in BUGIS,
and every gui crate should use BUGIS"; "BUGIS becomes the central GUI
library, exporting predefined and configured EGUI modules for re-use, that
carries the style guide. So that all Outram Park GUI uses BUGIS." First
written for kovan's Craft Report (#2125, the KOVAN 2027 UI/UX handover).

**Every OUTRAM PARK GUI crate** (kovan, kovan-web, dhoby-ghaut, the digital
twin engine, every simulator and demo) takes from bugis: its colours
(`bugis::Theme`, Gruvbox), its type scale and controls (`bugis::style`), its
shared widgets, and egui itself (`bugis::egui`). These rules bind every GUI
crate as if written in its own `AGENTS.md`, which points here.

### The type scale is code, not advice

`bugis::style::type_scale` holds the sizes (logical points; platform DPI
and egui zoom apply on top):

| Element | Points |
|---|---:|
| Page heading | 26 |
| Section heading | 20 |
| Main and secondary navigation tabs | 18 |
| Workflow-stage tabs | 16 |
| Questions, card titles, listed titles | 17.5 |
| Research content, labels, inputs, buttons | 16 |
| Supporting descriptions | 14 |
| Nonessential metadata | 13 |
| Code, TOML and the editor (monospace, `CODE`) | 14 |
| Data-table cells (`TABLE`) | 14 |

Standard buttons are 40 pt tall (`style::button`), a page's primary action
is `style::primary_button`, a page calls `style::reading_style` and a
navigation row `style::navigation_style`. **Never write a literal font size
or button height at a call site**: add a role to `bugis::style` instead,
so every GUI changes together.

**Whole-app default (2026-12-17).** `style::apply_type_scale(ctx)` sets
egui's own text styles to the scale (Body and Button 16, Small 13, Heading
20, Monospace 14), so a plain `ui.label`, `ui.button` or `ui.small`
already draws at the shared sizes. Call it once per frame, after
`Theme::apply`; it writes only when the style differs. Before it, kovan
drew everything outside Craft Report and the Connections window at egui's
defaults (12.5 and 9 pt), which is what made the PDF reader's text small.

### The rules

1. **Human-first design.** Organise a page around the user's activity, not
   the implementation's modules. For every UI change, state the user's
   goal, the information they need, the next natural action, and the
   interactions that can go. Never remove a scientific capability to
   simplify a page.
2. **Readability is mandatory.** Use the shared styles above. Default text
   is comfortably readable; page headings, navigation, questions and
   user-authored content form a clear hierarchy. Never shrink text to fit
   more on screen.
3. **Consistent controls.** One set of font sizes, button heights, padding,
   spacing, selected states, dialog sizes and form fields, from bugis, not
   per-view styling.
4. **Content has priority.** The scientific content (the research, the
   simulation, the figure) is the visual focus; controls support reading,
   reasoning, annotating, linking and communicating without dominating.
5. **Minimise unnecessary interaction.** Prefer direct, meaningful actions
   (e.g. kovan's Supports / Contradicts over a generic Add then a choice).
   No cycling buttons, redundant dialogs or needless navigation. **Keep an
   explicit confirmation for every destructive operation.**
6. **Navigation preserves context.** Switching views never silently
   discards an open document, an editing session, unsaved work, research
   context or navigation history. Reuse the app's navigation; never add a
   second router.
7. **Responsive layouts.** Usable at every window size and scale factor
   (the mobile-first HARD RULE still binds demos): text wraps, dialogs do
   not grow without bound, controls stay reachable, nothing clips or
   overlaps. Use `type_scale::MAX_CONTENT_WIDTH` for text-heavy pages.
8. **Desktop and web are consistent.** The same interaction principles and
   semantics; platform differences only where infrastructure requires them.
   Never duplicate domain logic in a front end.
9. **The UI thread only draws** (the no-lagging HARD RULE): no expensive
   filesystem, Git, PDF, indexing or physics work inside a render callback;
   use the existing workers and caches, and show progress.
10. **Visual verification.** A UI change is checked by rendering it: the
    default scale, a larger one (150 %), a small window, long labels and
    titles, empty and populated states, wrapping, button reach, navigation.
    Compiling is not proof. When a screenshot or interactive check could not
    be made, say so in the hand-off.
11. **No data changes for cosmetic work.** Typography, navigation and layout
    changes never touch a schema, an identity, provenance or relationship
    semantics; authored data still changes only through the app's one write
    path.
12. **Keep the look.** Gruvbox Dark (default) and Light only; no decorative
    clutter, gratuitous animation or a second design system.

### Fonts and icons are bugis's (HARD RULE, 2026-12-16)

**Maintainer decision (KOVAN 2027 storyline fix):** reusable font assets,
symbols and icon definitions come from bugis, not from each application.

- `style::install_fonts(ctx)` gives every GUI the same fonts: egui's
  bundled set first (ordinary text unchanged), then as fallbacks the
  **JetBrains Mono Nerd Font** from ~~`kopitiam-neovim`~~ `kopitiam-fonts` (feature
  `kopitiam_font`, maintainer 2026-12-16: "kovan use kopitiam neovim
  jetbrains mono font via bugis"), then egui's own **Hack**. ~~Call it once
  per context beside `Theme::apply`~~ **CORRECTED 2026-12-16 (#2127):**
  `Theme::apply` calls it, so every GUI that applies the bugis theme has
  the fonts with no second call (pinned by
  `applying_the_theme_installs_the_fonts`; the simulators' symbols by
  `simulator_symbols_render_after_install`). Calling it again is harmless.
  The renderer stays the application's.
- **One copy of the font.** bugis re-exports ~~kopitiam's
  `icons::FONT_TTF` / `FONT_LICENSE`~~ **(CHANGED 2026-12-17, gh:#2128)**
  `kopitiam_fonts::JETBRAINS_MONO_NERD_TTF` / `_LICENSE` as
  `style::NERD_FONT_TTF` / `NERD_FONT_LICENSE`; never add a second copy of
  the TTF to this repository. The OFL-1.1 licence travels with it
  (`NOTICE`). ~~`kopitiam-neovim` 0.2.5 does not compile for wasm32, so the
  dependency is native-only and the browser build has Hack alone~~
  **CORRECTED 2026-12-17:** the font now lives in `kopitiam-fonts` 0.1.0
  (no_std, no dependencies; kopitiam gh-119), which builds for wasm32, so
  the feature works on every target and kovan-web turns it on too.
- `style::Icon` is the shared icon set; `style::icon_button` (30 pt
  target, tooltip required) and `style::grip` (a drag handle that never
  looks like a button) draw it. A new icon is a new `Icon` variant whose
  glyph `icons_render_after_install` proves draws **without** the Nerd
  Font too, so the browser draws it (`✕` U+2715 is only in the Nerd Font).

### UI scale (2026-12-16, #2129)

`bugis::ui_scale::UiScale` (features `egui` + `std`) is the one UI scale:
egui's zoom factor with A− / % / A+ controls, following Ctrl + / Ctrl −,
remembered in a file the application names in its platform config folder
(never a research library). kovan (100–200 %) and dhoby-ghaut's workbench
(60–300 %, where it came from) use it; a GUI wanting a scale setting takes
it, never a second copy.

## The HTR-10 plant reports where its steam generator is (gh:#2036, 2026-12-01)

`components::htr10_plant::draw_htr10_plant_layout` returns the canvas and
the steam generator's on-screen box (`Htr10PlantLayout`), so an HTGR
simulator's peak-fuel corner can keep clear of it (the rule is in
`outram-park-digital-twin-engine/AGENTS.md`). A new plant drawing for an
HTGR simulator reports its steam generator the same way. The corner widget
uses `egui_plot` and so lives in the engine, not here.

## Avoid writing macros (workspace rule, 2026-11-05)

Maintainer direction: macros make code harder to read and review. Do not
write new `macro_rules!` or proc macros in this crate; use functions,
generics, enums and plain `match` arms. Using std and dependency macros
(`vec!`, `format!`, derives) is fine. Full rule: root `CLAUDE.md`, "Avoid
writing macros".
