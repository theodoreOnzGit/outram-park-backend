// SPDX-License-Identifier: AGPL-3.0-only
//! The workspace's GUI style guide, in code (maintainer, 2026-12-16: "the
//! style guide should be hardcoded in BUGIS, and every gui crate should use
//! BUGIS"; first written for kovan's Craft Report, #2125).
//!
//! Every egui front end takes its text sizes, button heights and page
//! spacing from here, as it takes its colours from [`crate::Theme`]: no
//! literal font size at a call site. The rules that go with it are in
//! `crates/bugis/AGENTS.md`, "GUI style guide".
//!
//! | Element | Size (logical points) |
//! |---|---:|
//! | Page heading | 26 |
//! | Section heading | 20 |
//! | Main and secondary navigation tabs | 18 |
//! | Workflow-stage tabs | 16 |
//! | Questions, card titles, listed titles | 17.5 |
//! | Research content, labels, inputs, buttons | 16 |
//! | Supporting descriptions | 14 |
//! | Nonessential metadata | 13 |
//!
//! Sizes are logical points: the platform's DPI scaling (Windows, Wayland,
//! the browser) applies on top, and so does egui's zoom (Ctrl + / Ctrl −).

use alloc::string::String;

/// The type scale and control sizes.
pub mod type_scale {
    /// A page's own heading.
    pub const PAGE_HEADING: f32 = 26.0;
    /// A section heading.
    pub const SECTION_HEADING: f32 = 20.0;
    /// Main and secondary navigation tabs and their buttons.
    pub const NAVIGATION: f32 = 18.0;
    /// Workflow-stage tabs.
    pub const STAGE_TAB: f32 = 16.0;
    /// A question, a card's title, a title in a list.
    pub const PROMINENT: f32 = 17.5;
    /// Research content, labels, inputs and buttons.
    pub const BODY: f32 = 16.0;
    /// Supporting descriptions.
    pub const SUPPORTING: f32 = 14.0;
    /// Nonessential metadata.
    pub const METADATA: f32 = 13.0;
    /// Monospace text: code, TOML, an editor's buffer (2026-12-17, the
    /// kovan font audit).
    pub const CODE: f32 = 14.0;
    /// The cells of a data table: dense and aligned (2026-12-17).
    pub const TABLE: f32 = 14.0;
    /// A standard button's height.
    pub const BUTTON_HEIGHT: f32 = 40.0;
    /// The widest a page's content grows; wider windows leave a margin.
    pub const MAX_CONTENT_WIDTH: f32 = 1200.0;
    /// The smallest click target of a compact icon-only control (KOVAN 2027
    /// storyline fix: "approximately 28–32 logical-point").
    pub const ICON_TARGET: f32 = 30.0;
    /// An icon glyph's size inside such a control.
    pub const ICON: f32 = 18.0;
}

/// The JetBrains Mono Nerd Font Mono (OFL-1.1), re-exported from
/// `kopitiam-fonts`, its one copy in the workspace's dependency graph
/// (maintainer, 2026-12-16: "kovan use kopitiam neovim jetbrains mono font
/// via bugis"). With the `kopitiam_font` feature, on every target:
/// ~~native only, from `kopitiam-neovim`~~ **CHANGED 2026-12-17 (gh:#2128):**
/// the bytes moved into the dependency-free `kopitiam-fonts`, so the browser
/// build has it too ("Wasm will have it as well").
#[cfg(feature = "kopitiam_font")]
pub use kopitiam_fonts::JETBRAINS_MONO_NERD_TTF as NERD_FONT_TTF;

/// The Nerd Font's OFL-1.1 licence text, which must travel with it.
#[cfg(feature = "kopitiam_font")]
pub use kopitiam_fonts::JETBRAINS_MONO_NERD_LICENSE as NERD_FONT_LICENSE;

/// The name [`font_definitions`] registers the Nerd Font under.
pub const NERD_FONT: &str = "JetBrainsMonoNerdFontMono";

/// Whether this build registers the Nerd Font ([`NERD_FONT_TTF`]).
pub const HAS_NERD_FONT: bool = cfg!(feature = "kopitiam_font");

/// The fonts every OUTRAM PARK GUI draws with: egui's bundled fonts first,
/// so ordinary text looks as before, then the fallbacks, last:
///
/// - **JetBrains Mono Nerd Font** from `kopitiam-fonts` (OFL-1.1; feature
///   `kopitiam_font`, every target since 2026-12-17), for both the proportional and the
///   monospace family: arrows, `✕`, box drawing and the Nerd icons;
/// - egui's bundled **Hack** (MIT/Bitstream Vera licence, shipped in
///   `epaint_default_fonts`), for the proportional family, so a build
///   without the `kopitiam_font` feature still draws every [`Icon`].
///
/// **Why (KOVAN 2027 storyline fix, 2026-12-16).** egui's proportional text
/// is Ubuntu-Light, then NotoEmoji, then emoji-icon-font; Hack serves only
/// monospace. Arrows and shapes such as `↑ ↓ ▲ ▼ ≡ □` are in none of the
/// three, and `✕` (U+2715) is in no font egui ships, so a button labelled
/// with one drew a missing-glyph box on every platform (egui never reads
/// system fonts). [`Icon`] uses only glyphs Hack or egui's own fonts carry,
/// so it draws the same with or without the Nerd Font.
pub fn font_definitions() -> egui::FontDefinitions {
    let mut defs = egui::FontDefinitions::default();
    #[cfg(feature = "kopitiam_font")]
    {
        defs.font_data
            .insert(NERD_FONT.into(), alloc::sync::Arc::new(egui::FontData::from_static(NERD_FONT_TTF)));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            if let Some(list) = defs.families.get_mut(&family) {
                list.push(NERD_FONT.into());
            }
        }
    }
    if defs.font_data.contains_key("Hack") {
        if let Some(list) = defs.families.get_mut(&egui::FontFamily::Proportional) {
            if !list.iter().any(|f| f == "Hack") {
                list.push("Hack".into());
            }
        }
    }
    defs
}

/// Installs [`font_definitions`] on `ctx` once; later calls do nothing, so a
/// front end may call it every frame beside `Theme::apply`. It takes effect
/// from the next frame. The renderer stays the application's.
pub fn install_fonts(ctx: &egui::Context) {
    let id = egui::Id::new("bugis-style-fonts-installed");
    if ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        return;
    }
    ctx.set_fonts(font_definitions());
    ctx.data_mut(|d| d.insert_temp(id, true));
}

/// The shared icons of compact controls. Each glyph is drawn by a font
/// egui ships once [`install_fonts`] has run, on desktop and in the
/// browser alike; `icons_render_after_install` pins that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// A drag handle: drawn by [`grip`], never as a button.
    Drag,
    /// Move earlier in a row.
    MoveLeft,
    /// Move later in a row.
    MoveRight,
    /// Move earlier in a list.
    MoveUp,
    /// Move later in a list.
    MoveDown,
    /// Add an item.
    Add,
    /// Delete an item (the item is gone).
    Delete,
    /// Remove a link or an entry from a list (the item itself stays).
    Remove,
}

impl Icon {
    /// Every icon.
    pub const ALL: [Icon; 8] =
        [Icon::Drag, Icon::MoveLeft, Icon::MoveRight, Icon::MoveUp, Icon::MoveDown, Icon::Add, Icon::Delete, Icon::Remove];

    /// The glyph, and the font that draws it.
    pub fn glyph(self) -> &'static str {
        match self {
            Icon::Drag => "\u{2630}",      // ☰ emoji-icon-font
            Icon::MoveLeft => "\u{25C0}",  // ◀ NotoEmoji
            Icon::MoveRight => "\u{25B6}", // ▶ NotoEmoji
            Icon::MoveUp => "\u{25B2}",    // ▲ Hack (after install_fonts)
            Icon::MoveDown => "\u{25BC}",  // ▼ Hack (after install_fonts)
            Icon::Add => "+",              // Ubuntu-Light
            Icon::Delete => "\u{1F5D1}",   // 🗑 emoji-icon-font
            Icon::Remove => "\u{00D7}",    // × Ubuntu-Light
        }
    }
}

/// A compact icon-only button: at least [`type_scale::ICON_TARGET`] square,
/// the glyph at [`type_scale::ICON`], and `tooltip` on hover, which every
/// icon-only control must have.
pub fn icon_button(ui: &mut egui::Ui, icon: Icon, tooltip: &str) -> egui::Response {
    let side = type_scale::ICON_TARGET;
    ui.add(egui::Button::new(egui::RichText::new(icon.glyph()).size(type_scale::ICON)).min_size(egui::vec2(side, side)))
        .on_hover_text(tooltip)
}

/// A drag handle: [`Icon::Drag`] as a frameless, weak label of the same
/// target size, so it never reads as a move, add or delete button. Draw it
/// inside the app's `dnd_drag_source`, which supplies the grab cursor.
pub fn grip(ui: &mut egui::Ui, tooltip: &str) -> egui::Response {
    let side = type_scale::ICON_TARGET;
    let text = egui::RichText::new(Icon::Drag.glyph()).size(type_scale::ICON).color(ui.visuals().weak_text_color());
    ui.add_sized([side * 0.8, side], egui::Label::new(text).selectable(false)).on_hover_text(tooltip)
}

/// Text in a page heading's size, strong.
pub fn page_heading(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).size(type_scale::PAGE_HEADING).strong()
}

/// Text in a section heading's size, strong.
pub fn section_heading(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).size(type_scale::SECTION_HEADING).strong()
}

/// Prominent text: a question, a card title, a listed title.
pub fn prominent(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).size(type_scale::PROMINENT)
}

/// Supporting text, weaker.
pub fn supporting(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).size(type_scale::SUPPORTING).weak()
}

/// Metadata text, small and weak.
pub fn metadata(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).size(type_scale::METADATA).weak()
}

/// The type scale for a whole application (2026-12-17, maintainer: "do an
/// audit ok, for all the font in kovan, so we use BUGIS font"): egui's
/// text styles on `ctx`, so every page, panel, window and menu starts from
/// the shared sizes instead of egui's defaults (12.5 pt text, 9 pt small).
/// Body, button and input text at [`type_scale::BODY`], small text at
/// [`type_scale::METADATA`], headings at [`type_scale::SECTION_HEADING`],
/// monospace at [`type_scale::CODE`]. Writes only when a size differs, so
/// it is cheap to call every frame. Colours and spacing are untouched.
pub fn apply_type_scale(ctx: &egui::Context) {
    let sizes = [
        (egui::TextStyle::Body, type_scale::BODY),
        (egui::TextStyle::Button, type_scale::BODY),
        (egui::TextStyle::Small, type_scale::METADATA),
        (egui::TextStyle::Heading, type_scale::SECTION_HEADING),
        (egui::TextStyle::Monospace, type_scale::CODE),
    ];
    let differs = [egui::Theme::Dark, egui::Theme::Light].into_iter().any(|theme| {
        ctx.style_of(theme).text_styles.iter().any(|(style, font)| sizes.iter().any(|(s, size)| s == style && font.size != *size))
    });
    if differs {
        ctx.all_styles_mut(|style| {
            for (text_style, size) in sizes.clone() {
                if let Some(font) = style.text_styles.get_mut(&text_style) {
                    font.size = size;
                }
            }
        });
    }
}

/// The readable page style: body, button and input text at
/// [`type_scale::BODY`], small text at [`type_scale::METADATA`], headings at
/// [`type_scale::SECTION_HEADING`], roomier buttons and spacing. Call it at
/// the start of a page's own `ui`; colours are the theme's, untouched.
pub fn reading_style(ui: &mut egui::Ui) {
    let style = ui.style_mut();
    for (text_style, size) in [
        (egui::TextStyle::Body, type_scale::BODY),
        (egui::TextStyle::Button, type_scale::BODY),
        (egui::TextStyle::Small, type_scale::METADATA),
        (egui::TextStyle::Heading, type_scale::SECTION_HEADING),
    ] {
        if let Some(font) = style.text_styles.get_mut(&text_style) {
            font.size = size;
        }
    }
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.interact_size.y = 30.0;
}

/// Navigation rows (the tab bars, breadcrumbs): button and label text at
/// [`type_scale::NAVIGATION`], larger padding. Call it at the start of the
/// row's own `ui`, so it applies to that row and not the page around it.
pub fn navigation_style(ui: &mut egui::Ui) {
    let style = ui.style_mut();
    for text_style in [egui::TextStyle::Button, egui::TextStyle::Body] {
        if let Some(font) = style.text_styles.get_mut(&text_style) {
            font.size = type_scale::NAVIGATION;
        }
    }
    style.spacing.button_padding = egui::vec2(10.0, 6.0);
    style.spacing.item_spacing.x = 8.0;
}

/// Give idle input fields the theme's border, so an empty field still reads
/// as a field. Call it inside a form's own `ui`.
pub fn outline_fields(ui: &mut egui::Ui) {
    let outline = ui.visuals().widgets.noninteractive.bg_stroke;
    ui.visuals_mut().widgets.inactive.bg_stroke = outline;
}

/// Behind a text editor's Visual selection.
pub fn editor_selection_fill() -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(100, 140, 220, 90)
}

/// Behind a text editor's search and substitution matches.
pub fn editor_match_fill() -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(235, 150, 40, 120)
}

/// A page's primary action: filled with the theme's selection colour and
/// full height, so it stands out from the page's other buttons.
pub fn primary_button(ui: &egui::Ui, text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text).size(type_scale::BODY).strong().color(ui.visuals().strong_text_color()))
        .fill(ui.visuals().selection.bg_fill)
        .min_size(egui::vec2(180.0, type_scale::BUTTON_HEIGHT))
}

/// A standard button, full height.
pub fn button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text).size(type_scale::BODY)).min_size(egui::vec2(0.0, type_scale::BUTTON_HEIGHT))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole-app type scale reaches every text style egui draws with
    /// (dark and light), and a second call changes nothing.
    #[test]
    fn the_type_scale_applies_to_the_whole_context() {
        let ctx = egui::Context::default();
        crate::Theme::default().apply(&ctx);
        apply_type_scale(&ctx);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let style = ctx.style_of(theme);
            let size = |t: egui::TextStyle| style.text_styles[&t].size;
            assert_eq!(size(egui::TextStyle::Body), type_scale::BODY);
            assert_eq!(size(egui::TextStyle::Button), type_scale::BODY);
            assert_eq!(size(egui::TextStyle::Small), type_scale::METADATA);
            assert_eq!(size(egui::TextStyle::Heading), type_scale::SECTION_HEADING);
            assert_eq!(size(egui::TextStyle::Monospace), type_scale::CODE);
        }
        let before = ctx.style_of(egui::Theme::Dark);
        apply_type_scale(&ctx);
        assert!(alloc::sync::Arc::ptr_eq(&before, &ctx.style_of(egui::Theme::Dark)), "no write when nothing differs");
    }

    /// The hierarchy the style guide asks for: headings over prominent text
    /// over body over supporting over metadata; buttons at least 38 pt.
    #[test]
    fn the_type_scale_keeps_its_hierarchy() {
        use type_scale::*;
        assert!(PAGE_HEADING > SECTION_HEADING && SECTION_HEADING > PROMINENT);
        assert!(NAVIGATION >= PROMINENT && PROMINENT > BODY && BODY > SUPPORTING && SUPPORTING > METADATA);
        assert!((38.0..=42.0).contains(&BUTTON_HEIGHT));
    }

    /// Whether `c` draws as itself in the proportional family, judged by
    /// the atlas image egui lays out for it: a missing glyph shares the
    /// replacement box's image. (`Fonts::has_glyph` is not used: in egui
    /// 0.36 it answers false for any glyph of the face that also holds the
    /// replacement box, NotoEmoji here, so `◀` read as missing.)
    fn draws(ctx: &egui::Context, c: char) -> bool {
        let font = egui::FontId::proportional(type_scale::ICON);
        let uv = |c: char| {
            let g = ctx.fonts_mut(|f| f.layout_no_wrap(alloc::string::ToString::to_string(&c), font.clone(), egui::Color32::WHITE));
            g.rows[0].row.glyphs[0].uv_rect
        };
        uv(c) != uv('\u{10FFFD}')
    }

    /// The symbols the simulators' labels use (dhoby-ghaut's mc_demo and
    /// workbench, surveyed 2026-12-16, #2127) all draw once
    /// [`install_fonts`] has run, without the Nerd Font, so in the browser
    /// too; `→ ● ↓` are boxes before it.
    #[test]
    fn simulator_symbols_render_after_install() {
        let plain = egui::Context::default();
        let _ = plain.run_ui(Default::default(), |_| {});
        for c in ['\u{2192}', '\u{25CF}', '\u{2193}'] {
            assert!(!draws(&plain, c), "{c} should be a box by default");
        }
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let _ = ctx.run_ui(Default::default(), |_| {});
        for c in "\u{2212}\u{25B6}\u{221E}\u{23F8}\u{221A}\u{25A0}\u{2192}\u{21BB}\u{25CF}\u{2248}\u{26A0}\u{27F3}\u{2193}\u{2264}\u{27F2}".chars() {
            assert!(draws(&ctx, c), "{c} draws a box");
        }
    }

    /// A GUI that only applies the theme gets the fonts too (#2127): every
    /// simulator calls `Theme::apply`, so none is left drawing boxes.
    #[test]
    fn applying_the_theme_installs_the_fonts() {
        let ctx = egui::Context::default();
        crate::Theme::default().apply(&ctx);
        let _ = ctx.run_ui(Default::default(), |_| {});
        assert!(draws(&ctx, '\u{2192}') && draws(&ctx, '\u{25B2}'));
    }

    /// The cause of the missing-glyph boxes, and the fix: without
    /// [`install_fonts`] the proportional family has no `▲ ▼ ↑ ↓`; with it
    /// every [`Icon`] draws. `✕`, which the storyline used for delete, is
    /// in no font egui ships; it draws only with the Nerd Font, so no icon
    /// may use it (the browser build has no Nerd Font).
    #[test]
    fn icons_render_after_install() {
        let plain = egui::Context::default();
        let _ = plain.run_ui(Default::default(), |_| {});
        for c in ['\u{25B2}', '\u{25BC}', '\u{2191}', '\u{2193}', '\u{2715}'] {
            assert!(!draws(&plain, c), "{c} should be a box by default");
        }
        assert!(draws(&plain, '\u{25C0}') && draws(&plain, 'a'));
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        install_fonts(&ctx);
        let _ = ctx.run_ui(Default::default(), |_| {});
        for icon in Icon::ALL {
            for c in icon.glyph().chars() {
                assert!(draws(&ctx, c), "{icon:?} draws a box");
            }
        }
        // `✕` and a Nerd icon (the Rust devicon) draw only with the Nerd Font.
        assert_eq!(draws(&ctx, '\u{2715}'), HAS_NERD_FONT);
        assert_eq!(draws(&ctx, '\u{E7A8}'), HAS_NERD_FONT);
        // Ordinary text keeps its own font: the shared fonts are fallbacks.
        let defs = font_definitions();
        let list = defs.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
        assert_eq!(list.first().map(|s| s.as_str()), Some("Ubuntu-Light"));
        assert_eq!(list.last().map(|s| s.as_str()), Some("Hack"));
        assert_eq!(list.iter().any(|f| f == NERD_FONT), HAS_NERD_FONT);
        let mono = defs.families.get(&egui::FontFamily::Monospace).cloned().unwrap_or_default();
        assert_eq!(mono.first().map(|s| s.as_str()), Some("Hack"));
    }

    /// Icon buttons and the grip meet the click target.
    #[test]
    fn icon_controls_meet_the_click_target_headless() {
        let ctx = egui::Context::default();
        let _ = ctx.run_ui(Default::default(), |ui| {
            for icon in Icon::ALL {
                let r = icon_button(ui, icon, "tip");
                assert!(r.rect.width() >= type_scale::ICON_TARGET && r.rect.height() >= type_scale::ICON_TARGET);
            }
            let g = grip(ui, "drag");
            assert!(g.rect.height() >= type_scale::ICON_TARGET);
        });
    }

    /// The styles reach the page's text sizes, headless.
    #[test]
    fn the_styles_set_the_page_sizes_headless() {
        let ctx = egui::Context::default();
        let _ = ctx.run_ui(Default::default(), |ui| {
            reading_style(ui);
            let body = ui.style().text_styles.get(&egui::TextStyle::Body).map(|f| f.size);
            assert_eq!(body, Some(type_scale::BODY));
            let _ = ui.label(page_heading("All Reports"));
            let _ = ui.label(section_heading("s"));
            let _ = ui.label(prominent("p"));
            let _ = ui.label(supporting("s"));
            let _ = ui.label(metadata("m"));
            let _ = ui.add(primary_button(ui, "Create"));
            let b = ui.add(button("Open"));
            assert!(b.rect.height() >= type_scale::BUTTON_HEIGHT);
            ui.horizontal(|ui| {
                navigation_style(ui);
                let nav = ui.style().text_styles.get(&egui::TextStyle::Button).map(|f| f.size);
                assert_eq!(nav, Some(type_scale::NAVIGATION));
            });
        });
    }
}
