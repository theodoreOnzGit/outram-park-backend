// SPDX-License-Identifier: AGPL-3.0-only
//! The live preview behind Dump Results' **Write equation** (maintainer,
//! 2026-12-21: "i want live-preview of latex so we can derive"; "can u try
//! the typst-mitex stack").
//!
//! A derivation is LaTeX as it goes between `\begin{document}` and
//! `\end{document}`: prose, `$…$` inline maths and `$$…$$`, `\[…\]` or
//! `\begin{equation}` display maths, nothing more (maintainer: "No need for
//! section, subsection and so on"). The `.tex` file kovan saves around it
//! compiles with ordinary LaTeX (`kovan_core::research::report::equation_tex`);
//! this module only draws it, without LaTeX:
//!
//! 1. [`blocks`] splits the body into paragraphs at blank lines, as LaTeX
//!    does, never inside display maths. Each paragraph is typeset and
//!    cached on its own, so typing re-typesets one paragraph and an error
//!    is shown against the paragraph it is in.
//! 2. **MiTeX** (`mitex`, Apache-2.0, <https://github.com/mitex-rs/mitex>)
//!    converts the paragraph to Typst markup ([`to_typst`]).
//! 3. [`rename_math`] corrects the symbol names MiTeX 0.2.4 emits that
//!    Typst has since renamed ([`RENAMES`], from MiTeX's own 0.2.4 → 0.2.8
//!    changes). MiTeX 0.2.4 cannot take them as a command table: its
//!    `convert_inner` parses with the caller's table but converts with its
//!    built-in one (fixed upstream after 0.2.4, unpublished on crates.io on
//!    2026-12-21). Only identifiers inside maths are renamed, where a
//!    multi-letter name can only be a command (`T_{out}` is `T _(o u t )`).
//! 4. **Typst** (`typst`, `typst-layout`, `typst-render`, Apache-2.0,
//!    <https://github.com/typst/typst>) lays the markup out against MiTeX's
//!    Typst scope (vendored and patched in `third_party/mitex-0.2.4/`) with
//!    the STIX Two fonts from BUGIS (`bugis::math_fonts`, OFL-1.1), and
//!    renders it to pixels ([`Typesetter::render`]).
//!
//! **What the preview is not.** It is MiTeX's reading of the LaTeX, not
//! LaTeX's: a command MiTeX does not know is an error here that LaTeX might
//! accept, and MiTeX accepts some input LaTeX rejects (an unclosed `{`).
//! The saved `.tex` is the authority; the preview is for deriving.
//!
//! Typesetting runs on a worker thread ([`EquationPreview`]), never in a
//! frame (KOVAN UI rule 9): about 2–7 ms a paragraph, measured 2026-12-21
//! on the maintainer's desktop, but a whole derivation on first open is
//! many paragraphs.

use std::sync::OnceLock;
use std::thread::JoinHandle;

use typst::diag::{FileError, FileResult};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};

/// MiTeX's Typst scope (`mitex-scope`), as vendored: `(path, text)`, the
/// path as `specs/mod.typ` imports it.
const SCOPE_FILES: [(&str, &str); 3] = [
    ("specs/mod.typ", include_str!("../../third_party/mitex-0.2.4/specs/mod.typ")),
    ("specs/prelude.typ", include_str!("../../third_party/mitex-0.2.4/specs/prelude.typ")),
    ("specs/latex/standard.typ", include_str!("../../third_party/mitex-0.2.4/specs/latex/standard.typ")),
];

/// Typst symbol names MiTeX 0.2.4 emits that Typst 0.15 renamed: `(MiTeX
/// 0.2.4, Typst 0.15)`. Taken from MiTeX's own `standard.typ` changes
/// between 0.2.4 (commit `f52d6c19ba`) and 0.2.8 (tag `0.2.8`, 2026-12-09),
/// plus `arrow.l.dash`/`arrow.r.dash`, renamed `dashed` in Typst.
/// `every_renamed_symbol_typesets` checks each new name compiles. Delete
/// this table when a MiTeX that emits Typst 0.15 names is on crates.io.
pub(crate) const RENAMES: [(&str, &str); 31] = [
    ("diff", "partial"),
    ("sect", "inter"),
    ("sect.big", "inter.big"),
    ("sect.double", "inter.double"),
    ("sect.sq", "inter.sq"),
    ("angle.l", "chevron.l"),
    ("angle.r", "chevron.r"),
    ("plus.circle", "plus.o"),
    ("plus.circle.big", "plus.o.big"),
    ("minus.circle", "minus.o"),
    ("times.circle", "times.o"),
    ("times.circle.big", "times.o.big"),
    ("dot.circle", "dot.o"),
    ("dot.circle.big", "dot.o.big"),
    ("ast.circle", "convolve.o"),
    ("dash.circle", "dash.o"),
    ("circle.nested", "compose.o"),
    ("bracket.l.double", "bracket.stroked.l"),
    ("bracket.r.double", "bracket.stroked.r"),
    ("planck.reduce", "planck"),
    ("ohm.inv", "Omega.inv"),
    ("arrow.l.dash", "arrow.l.dashed"),
    ("arrow.r.dash", "arrow.r.dashed"),
    ("gt.tri", "gt.closed"),
    ("gt.tri.eq", "gt.closed.eq"),
    ("gt.tri.eq.not", "gt.closed.eq.not"),
    ("gt.tri.not", "gt.closed.not"),
    ("lt.tri", "lt.closed"),
    ("lt.tri.eq", "lt.closed.eq"),
    ("lt.tri.eq.not", "lt.closed.eq.not"),
    ("lt.tri.not", "lt.closed.not"),
];

/// The text size of the preview, in pt: BUGIS's research-content size, so
/// the typeset prose reads like the rest of KOVAN (rule 2).
const TEXT_PT: f32 = 16.0;

/// Split a derivation's body into paragraphs: a blank line ends one, as in
/// LaTeX, except inside `$$…$$`, `\[…\]` or a `\begin…\end` environment.
/// A paragraph that is only comments and spaces is dropped.
pub(crate) fn blocks(body: &str) -> Vec<String> {
    block_spans(body).into_iter().map(|(text, _)| text).collect()
}

/// [`blocks`], each with the 0-based source lines it came from (first and
/// last, inclusive): what the preview follows the caret by (2026-12-21).
pub(crate) fn block_spans(body: &str) -> Vec<(String, (usize, usize))> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut first = 0;
    let mut display = false;
    let mut bracket = 0i32;
    let mut env = 0i32;
    for (i, line) in body.lines().enumerate() {
        if line.trim().is_empty() && !display && bracket <= 0 && env <= 0 {
            push_block(&mut out, &mut cur, (first, i.saturating_sub(1)));
            continue;
        }
        let code = without_comment(line);
        display ^= code.matches("$$").count() % 2 == 1;
        bracket += code.matches("\\[").count() as i32 - code.matches("\\]").count() as i32;
        env += code.matches("\\begin{").count() as i32 - code.matches("\\end{").count() as i32;
        if cur.is_empty() {
            first = i;
        }
        cur.push_str(line);
        cur.push('\n');
    }
    let last = body.lines().count().saturating_sub(1);
    push_block(&mut out, &mut cur, (first, last));
    out
}

/// The paragraph of `body` that line `caret_line` is in (on a blank line,
/// the one above), and how far down it the line is (0 to 1, by line).
pub(crate) fn paragraph_of(body: &str, caret_line: usize) -> Option<(usize, f32)> {
    let spans = block_spans(body);
    let i = spans.iter().rposition(|(_, (first, _))| *first <= caret_line).unwrap_or(0);
    let (_, (first, last)) = spans.get(i)?;
    let within = ((caret_line.min(*last).max(*first) - first) as f32 + 0.5) / (last - first + 1) as f32;
    Some((i, within))
}

/// Where to centre the window `view` (top, bottom) to show a paragraph
/// drawn at `para` (top, bottom) with the caret `within` it (0 to 1), or
/// `None` when it is comfortably in view: inside the middle 60 % of the
/// window. A paragraph taller than 60 % of the window (a long
/// derivation) is followed by the caret's line within it instead.
pub(crate) fn follow_target(para: (f32, f32), within: f32, view: (f32, f32)) -> Option<f32> {
    let h = (view.1 - view.0).max(1.0);
    let margin = 0.2 * h;
    let (top, bottom) = (view.0 + margin, view.1 - margin);
    if para.1 - para.0 > 0.6 * h {
        let y = para.0 + within.clamp(0.0, 1.0) * (para.1 - para.0);
        return if y >= top && y <= bottom { None } else { Some(y) };
    }
    if para.0 >= top && para.1 <= bottom { None } else { Some((para.0 + para.1) / 2.0) }
}

/// The source line (0-based) a click at height `y` on a paragraph drawn
/// at `para` (top, bottom) means, for a paragraph from source lines
/// `span` (first, last): the line at the same fraction of the way down
/// (2026-12-21: "clicking on any equation in the preview should also bring
/// us to the right line in kvim editor").
pub(crate) fn line_at(span: (usize, usize), para: (f32, f32), y: f32) -> usize {
    let lines = span.1.saturating_sub(span.0) + 1;
    let fraction = ((y - para.0) / (para.1 - para.0).max(1.0)).clamp(0.0, 1.0);
    (span.0 + (fraction * lines as f32) as usize).min(span.1)
}

/// Move `cur` into `out`, with its `lines`, when it holds more than
/// comments and spaces.
fn push_block(out: &mut Vec<(String, (usize, usize))>, cur: &mut String, lines: (usize, usize)) {
    let text = std::mem::take(cur);
    if text.lines().any(|l| !without_comment(l).trim().is_empty()) {
        out.push((text.trim_end().to_string(), lines));
    }
}

/// `line` up to its first unescaped `%` (a LaTeX comment).
fn without_comment(line: &str) -> &str {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'%' => return &line[..i],
            _ => i += 1,
        }
    }
    line
}

/// One paragraph of LaTeX as Typst markup: MiTeX's text-mode conversion,
/// with [`rename_math`] applied.
///
/// # Errors
///
/// MiTeX's message, when it cannot read the paragraph (an unclosed `$$`).
pub(crate) fn to_typst(block: &str) -> Result<String, String> {
    match mitex::convert_text(block, None) {
        Ok(t) => Ok(rename_math(&t)),
        Err(e) => Err(e),
    }
}

/// The new name of a symbol MiTeX 0.2.4 emits, when Typst renamed it.
fn renamed(word: &str) -> Option<&'static str> {
    RENAMES.iter().find(|(old, _)| *old == word).map(|(_, new)| *new)
}

/// Rename [`RENAMES`]' symbols where they stand as identifiers inside
/// maths (`$…$`) in Typst markup `typ`. Prose, strings (`"diff"`) and
/// content blocks (`#textmath[diff]`) are copied unchanged, as is every
/// escaped character (`\$`).
pub(crate) fn rename_math(typ: &str) -> String {
    let c: Vec<char> = typ.chars().collect();
    let mut out = String::with_capacity(typ.len());
    let mut math = false;
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '\\' {
            out.push(ch);
            if i + 1 < c.len() {
                out.push(c[i + 1]);
            }
            i += 2;
        } else if ch == '$' {
            math = !math;
            out.push(ch);
            i += 1;
        } else if !math {
            out.push(ch);
            i += 1;
        } else if ch == '"' {
            i = copy_string(&c, i, &mut out);
        } else if ch == '#' {
            out.push(ch);
            i += 1;
            while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '.' || c[i] == '-' || c[i] == '_') {
                out.push(c[i]);
                i += 1;
            }
            if i < c.len() && c[i] == '[' {
                i = copy_content(&c, i, &mut out);
            }
        } else if ch.is_ascii_alphabetic() {
            let start = i;
            while i < c.len()
                && (c[i].is_ascii_alphanumeric() || (c[i] == '.' && i + 1 < c.len() && c[i + 1].is_ascii_alphabetic()))
            {
                i += 1;
            }
            let word: String = c[start..i].iter().collect();
            out.push_str(renamed(&word).unwrap_or(&word));
        } else {
            out.push(ch);
            i += 1;
        }
    }
    out
}

/// Copy the string literal starting at `c[i]` (`"`) into `out`; the index
/// after it.
fn copy_string(c: &[char], mut i: usize, out: &mut String) -> usize {
    out.push(c[i]);
    i += 1;
    while i < c.len() {
        out.push(c[i]);
        if c[i] == '\\' && i + 1 < c.len() {
            out.push(c[i + 1]);
            i += 2;
            continue;
        }
        i += 1;
        if c[i - 1] == '"' {
            break;
        }
    }
    i
}

/// Copy the content block starting at `c[i]` (`[`), nested brackets and
/// escapes included, into `out`; the index after it.
fn copy_content(c: &[char], mut i: usize, out: &mut String) -> usize {
    let mut depth = 0usize;
    while i < c.len() {
        let ch = c[i];
        out.push(ch);
        i += 1;
        match ch {
            '\\' if i < c.len() => {
                out.push(c[i]);
                i += 1;
            }
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    i
}

/// A Typst string literal holding `s`.
fn typst_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A rendered paragraph: premultiplied RGBA, `width × height` pixels.
#[derive(Clone)]
pub(crate) struct Rendered {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

/// What [`Typesetter::render`] draws with: the page width and pixel
/// density, and the text colour, which together key the cache.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Look {
    /// The page width, in pt.
    pub(crate) width_pt: f32,
    /// Pixels per pt (egui's pixels per point).
    pub(crate) pixels_per_pt: f32,
    /// The text colour, RGB.
    pub(crate) colour: [u8; 3],
}

/// Typst's standard library, the STIX Two fonts and MiTeX's scope, built
/// once ([`Typesetter::shared`]) and shared by every compile.
pub(crate) struct Typesetter {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
    scope: Vec<(FileId, Bytes)>,
}

/// One compile: the shared [`Typesetter`] and this paragraph's document.
struct Compile<'a> {
    set: &'a Typesetter,
    main: Source,
}

/// The id of project file `path`.
fn project_file(path: &str) -> FileId {
    match VirtualPath::new(path) {
        Ok(p) => FileId::new(RootedPath::new(VirtualRoot::Project, p)),
        // Panic justification: every caller passes one of this module's
        // own constant relative paths, which are valid virtual paths.
        Err(e) => panic!("{path} is not a valid Typst path: {e:?}"),
    }
}

impl World for Compile<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &self.set.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &self.set.book
    }
    fn main(&self) -> FileId {
        self.main.id()
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main.id() {
            return Ok(self.main.clone());
        }
        match self.file(id) {
            Ok(bytes) => match std::str::from_utf8(&bytes) {
                Ok(text) => Ok(Source::new(id, text.to_string())),
                Err(_) => Err(FileError::InvalidUtf8),
            },
            Err(e) => Err(e),
        }
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        match self.set.scope.iter().find(|(f, _)| *f == id) {
            Some((_, b)) => Ok(b.clone()),
            None => Err(FileError::NotFound(std::path::PathBuf::from(format!("{id:?}")))),
        }
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.set.fonts.get(index).cloned()
    }
    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        None
    }
}

impl Typesetter {
    /// Build one: parse the fonts, index them, load the scope.
    fn new() -> Self {
        let mut fonts = Vec::new();
        for f in bugis::math_fonts::ALL {
            fonts.extend(Font::iter(Bytes::new(f)));
        }
        let book = FontBook::from_fonts(&fonts);
        let scope = SCOPE_FILES.iter().map(|(p, t)| (project_file(p), Bytes::new(t.as_bytes()))).collect();
        Self { library: LazyHash::new(Library::default()), book: LazyHash::new(book), fonts, scope }
    }

    /// The process's one typesetter, built on first use.
    pub(crate) fn shared() -> &'static Typesetter {
        static SET: OnceLock<Typesetter> = OnceLock::new();
        SET.get_or_init(Typesetter::new)
    }

    /// The Typst document for paragraph markup `typ` drawn with `look`.
    fn document(typ: &str, look: Look) -> String {
        let [r, g, b] = look.colour;
        format!(
            "#import \"/specs/mod.typ\": mitex-scope\n\
             #set page(width: {w}pt, height: auto, margin: (x: 2pt, y: 6pt), fill: none)\n\
             #set text(font: \"STIX Two Text\", size: {TEXT_PT}pt, fill: rgb({r}, {g}, {b}), top-edge: \"bounds\", bottom-edge: \"bounds\")\n\
             #set par(leading: 0.6em)\n\
             #show math.equation: set text(font: \"STIX Two Math\")\n\
             #eval({src}, mode: \"markup\", scope: mitex-scope)\n",
            w = look.width_pt.max(40.0),
            src = typst_string(typ),
        )
    }

    /// Typeset paragraph `block` (LaTeX) with `look`.
    ///
    /// # Errors
    ///
    /// MiTeX's or Typst's messages, joined, when the paragraph cannot be
    /// converted or laid out.
    pub(crate) fn render(&self, block: &str, look: Look) -> Result<Rendered, String> {
        let typ = match to_typst(block) {
            Ok(t) => t,
            Err(e) => return Err(format!("LaTeX: {e}")),
        };
        let world = Compile { set: self, main: Source::new(project_file("main.typ"), Self::document(&typ, look)) };
        let doc = match typst::compile::<typst_layout::PagedDocument>(&world).output {
            Ok(d) => d,
            Err(errors) => {
                let msgs: Vec<String> = errors.iter().map(|d| d.message.to_string()).collect();
                return Err(msgs.join("; "));
            }
        };
        let Some(page) = doc.pages().first() else {
            return Err("nothing to typeset".to_string());
        };
        let options = typst_render::RenderOptions { pixel_per_pt: typst::utils::Scalar::new(f64::from(look.pixels_per_pt)), ..Default::default() };
        let pixmap = typst_render::render(page, &options);
        Ok(Rendered { width: pixmap.width(), height: pixmap.height(), rgba: pixmap.data().to_vec() })
    }
}

/// A paragraph's preview: its picture, or why there is none.
type Shown = Result<(Rendered, Option<egui::TextureHandle>), String>;

/// How long the body must rest before a paragraph's error is shown, so
/// the half-typed states between keystrokes (an unclosed `$`, a `\frac{`)
/// do not flash errors (maintainer, 2026-12-21: "the blinky effect is way
/// too painful on the eyes").
const ERROR_DELAY: std::time::Duration = std::time::Duration::from_millis(750);

/// The live preview's state: rendered paragraphs by their text, the
/// worker typesetting the ones not rendered yet, and what each paragraph
/// last showed, so the page stays still while it re-typesets.
pub(crate) struct EquationPreview {
    look: Option<Look>,
    cache: Vec<(String, Shown)>,
    job: Option<(Look, JoinHandle<Vec<(String, Result<Rendered, String>)>>)>,
    /// The last good picture of each paragraph, by position: shown while
    /// its new text typesets or fails to.
    steady: Vec<Option<(egui::TextureHandle, egui::Vec2)>>,
    /// The body last drawn, and when it changed.
    last_body: String,
    edited: Option<std::time::Instant>,
    /// [`ERROR_DELAY`]; a test sets its own.
    error_delay: std::time::Duration,
    /// Where each paragraph was drawn, top and bottom, from the top of
    /// the preview's content: what [`Self::offset_for`] reads.
    placed: Vec<(f32, f32)>,
    /// Where each paragraph was drawn on screen last frame: its click area.
    hit: Vec<egui::Rect>,
}

impl Default for EquationPreview {
    fn default() -> Self {
        Self {
            look: None,
            cache: Vec::new(),
            job: None,
            steady: Vec::new(),
            last_body: String::new(),
            edited: None,
            error_delay: ERROR_DELAY,
            placed: Vec::new(),
            hit: Vec::new(),
        }
    }
}

impl EquationPreview {
    /// Collect a finished job, and start one for the paragraphs of `body`
    /// with no picture for `look`. Never waits: a running job is left to
    /// run, and the frame shows what is ready.
    pub(crate) fn update(&mut self, body: &str, look: Look) -> Vec<String> {
        let paragraphs = blocks(body);
        if self.job.as_ref().map(|(_, j)| j.is_finished()).unwrap_or(false) {
            if let Some((job_look, handle)) = self.job.take() {
                match handle.join() {
                    Ok(done) if Some(job_look) == self.look => {
                        for (text, result) in done {
                            self.cache.retain(|(t, _)| *t != text);
                            self.cache.push((text, result.map(|r| (r, None))));
                        }
                    }
                    Ok(_) => {}
                    Err(_) => self.cache.push((String::new(), Err("the typesetter stopped".to_string()))),
                }
                typst::comemo::evict(10);
            }
        }
        if self.look != Some(look) {
            self.look = Some(look);
            self.cache.clear();
        }
        // Keep the pictures still on the page, so the cache does not grow
        // with every keystroke.
        self.cache.retain(|(t, _)| paragraphs.contains(t));
        if self.job.is_none() {
            let missing: Vec<String> =
                paragraphs.iter().filter(|p| !self.cache.iter().any(|(t, _)| t == *p)).cloned().collect();
            if !missing.is_empty() {
                let handle = std::thread::spawn(move || {
                    let set = Typesetter::shared();
                    missing.into_iter().map(|p| {
                        let r = set.render(&p, look);
                        (p, r)
                    }).collect()
                });
                self.job = Some((look, handle));
            }
        }
        paragraphs
    }


    /// Whether a job is typesetting.
    pub(crate) fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Where paragraph `i` was drawn on screen last frame (tests).
    #[cfg(test)]
    pub(crate) fn paragraph_rect(&self, i: usize) -> Option<egui::Rect> {
        self.hit.get(i).copied()
    }

    /// Wait for the running job and collect it (tests and screenshots).
    #[cfg(test)]
    pub(crate) fn settle(&mut self, body: &str, look: Look) {
        for _ in 0..1000 {
            self.update(body, look);
            if !self.busy() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// How many paragraphs are drawn as pictures (uploaded), and how many
    /// as errors (tests).
    #[cfg(test)]
    pub(crate) fn drawn(&self) -> (usize, Vec<String>) {
        let pictures = self.cache.iter().filter(|(_, r)| matches!(r, Ok((_, Some(_))))).count();
        let errors = self.cache.iter().filter_map(|(_, r)| r.as_ref().err().cloned()).collect();
        (pictures, errors)
    }

    /// Paragraph `text`'s preview, uploading its picture on first use:
    /// `None` while it is being typeset.
    fn shown(&mut self, ctx: &egui::Context, text: &str) -> Option<Result<(egui::TextureHandle, egui::Vec2), String>> {
        let pixels_per_pt = self.look.map(|l| l.pixels_per_pt).unwrap_or(1.0);
        let (_, shown) = self.cache.iter_mut().find(|(t, _)| t == text)?;
        Some(match shown {
            Ok((r, tex)) => {
                let handle = tex.get_or_insert_with(|| {
                    let image = egui::ColorImage::from_rgba_premultiplied([r.width as usize, r.height as usize], &r.rgba);
                    ctx.load_texture("kovan-equation", image, egui::TextureOptions::LINEAR)
                });
                Ok((handle.clone(), egui::vec2(r.width as f32, r.height as f32) / pixels_per_pt))
            }
            Err(e) => Err(e.clone()),
        })
    }

    /// Draw the preview of `body` in `ui`, one paragraph under another.
    ///
    /// Nothing blinks while the researcher types (2026-12-21): a paragraph
    /// being typeset keeps its last picture (nothing, before its first),
    /// never a placeholder; a paragraph that does not typeset keeps its
    /// last picture too, with the error under it once the body has rested
    /// [`ERROR_DELAY`] (with its source, when it has never typeset).
    ///
    /// GUI drawing code, exempt from the reaching-test rule; what it shows
    /// is pinned by `craft_report`'s headless equation test.
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, body: &str) {
        let _ = self.ui_following(ui, body, None);
    }

    /// [`Self::ui`] for an editor's caret on line `caret.0`: its paragraph
    /// gets a faint band; when `caret.1` (the caret has rested) and the
    /// paragraph is not comfortably in view, the preview glides to centre
    /// it ([`follow_target`]). Half a window of space follows the last
    /// paragraph, so the last equation can sit mid-window too
    /// (maintainer, 2026-12-21: "the last equations are still at the
    /// bottom of the screen").
    ///
    /// GUI drawing code, exempt from the reaching-test rule; drawn by
    /// `vim_extras_in_the_equation_editor`.
    ///
    /// Each paragraph is clickable: the source line clicked
    /// ([`line_at`]), 0-based, is returned.
    pub(crate) fn ui_following(&mut self, ui: &mut egui::Ui, body: &str, caret: Option<(usize, bool)>) -> Option<usize> {
        let current = caret.and_then(|(line, _)| paragraph_of(body, line));
        let spans = block_spans(body);
        let mut clicked = None;
        self.hit.clear();
        let c = ui.visuals().text_color();
        let width = ui.available_width();
        let look = Look {
            // Whole 20 pt steps, so dragging the window does not re-typeset
            // on every pixel.
            width_pt: ((width - 8.0) / 20.0).floor().max(2.0) * 20.0,
            pixels_per_pt: ui.ctx().pixels_per_point(),
            colour: [c.r(), c.g(), c.b()],
        };
        let paragraphs = self.update(body, look);
        if body != self.last_body {
            self.last_body = body.to_string();
            self.edited = Some(std::time::Instant::now());
        }
        let rested = self.edited.map(|t| t.elapsed()).unwrap_or(self.error_delay);
        let settled = rested >= self.error_delay;
        self.steady.resize(paragraphs.len(), None);
        if paragraphs.is_empty() {
            ui.add(egui::Label::new(super::theme::supporting(
                "Write LaTeX on the left: prose, $…$ for inline maths, $$…$$ for a displayed equation. A blank line starts a new paragraph.",
            )).wrap());
        }
        let top = ui.cursor().min.y;
        self.placed.clear();
        for (i, p) in paragraphs.iter().enumerate() {
            let y0 = ui.cursor().min.y - top;
            let shown = self.shown(ui.ctx(), p);
            if let Some(Ok((tex, size))) = &shown {
                self.steady[i] = Some((tex.clone(), *size));
            }
            if let Some((tex, size)) = &self.steady[i] {
                ui.add(egui::Image::new((tex.id(), *size)));
            }
            if let (Some(Err(e)), true) = (&shown, settled) {
                if self.steady[i].is_none() {
                    ui.add(egui::Label::new(super::theme::supporting(p.as_str())).wrap());
                }
                ui.add(egui::Label::new(super::theme::metadata(e.as_str()).color(ui.visuals().error_fg_color)).wrap());
            }
            let y1 = ui.cursor().min.y - top;
            self.placed.push((y0, y1));
            // A click goes to its line in the editor.
            let rect = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), (top + y0)..=(top + y1));
            self.hit.push(rect);
            let response = ui
                .interact(rect, ui.id().with(("equation-paragraph", i)), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                if let (Some(at), Some((_, span))) = (response.interact_pointer_pos(), spans.get(i)) {
                    clicked = Some(line_at(*span, (top + y0, top + y1), at.y));
                }
            }
            if current.map(|(c, _)| c) == Some(i) {
                let x = ui.max_rect().x_range();
                ui.painter().rect_filled(
                    egui::Rect::from_x_y_ranges(x, (top + y0 - 2.0)..=(top + y1 + 2.0)),
                    2.0,
                    egui::Color32::from_rgba_unmultiplied(255, 230, 60, 14),
                );
            }
            ui.add_space(6.0);
        }
        // Scroll past the end, so the last paragraph can be centred.
        let view = ui.clip_rect();
        ui.add_space(view.height() * 0.5);
        if let (Some((_, true)), Some((i, within))) = (caret, current) {
            if let Some(&(y0, y1)) = self.placed.get(i) {
                if let Some(y) = follow_target((top + y0, top + y1), within, (view.min.y, view.max.y)) {
                    let at = egui::Rect::from_center_size(egui::pos2(view.center().x, y), egui::vec2(1.0, 1.0));
                    ui.scroll_to_rect(at, Some(egui::Align::Center));
                }
            }
        }
        if self.busy() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
        } else if !settled {
            ui.ctx().request_repaint_after(self.error_delay.saturating_sub(rested));
        }
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOK: Look = Look { width_pt: 400.0, pixels_per_pt: 1.0, colour: [0, 0, 0] };

    /// Paragraphs break at blank lines as in LaTeX, never inside display
    /// maths or an environment, and a comment-only paragraph is dropped.
    #[test]
    fn a_body_splits_into_paragraphs_at_blank_lines_outside_display_maths() {
        let body = "The balance:\n\n$$\na = b\n\nc = d\n$$\n\n\\begin{aligned}\nx\n\n&= y\n\\end{aligned}\n\n% only a comment\n\nso 50\\% of $x$. % trailing\n";
        let b = blocks(body);
        assert_eq!(b.len(), 4, "{b:#?}");
        assert_eq!(b[0], "The balance:");
        assert!(b[1].starts_with("$$") && b[1].contains("c = d"));
        assert!(b[2].contains("&= y"));
        assert_eq!(b[3], "so 50\\% of $x$. % trailing");
        assert!(blocks("  \n% x\n\n").is_empty());
    }

    /// Renames touch identifiers inside maths only: never prose, strings,
    /// content blocks or a longer name that merely starts the same.
    #[test]
    fn renames_apply_to_maths_identifiers_only() {
        assert_eq!(rename_math("the diff $frac(diff T, diff t)$ diff"), "the diff $frac(partial T, partial t)$ diff");
        assert_eq!(rename_math("$plus.circle.big x angle.l$"), "$plus.o.big x chevron.l$");
        assert_eq!(rename_math("$op(\"diff\") #textmath[diff]; difff sect$"), "$op(\"diff\") #textmath[diff]; difff inter$");
        assert_eq!(rename_math("\\$ diff \\$ $diff$"), "\\$ diff \\$ $partial$");
        assert_eq!(typst_string("a\\b\"c\nd"), "\"a\\\\b\\\"c\\nd\"");
    }

    /// The commands whose names changed now typeset, through the whole
    /// path: MiTeX, the renames, the vendored scope and Typst.
    #[test]
    fn every_renamed_symbol_typesets() {
        let set = Typesetter::shared();
        let mut failed = Vec::new();
        for cmd in [
            "partial", "cap", "bigcap", "Cap", "sqcap", "langle", "rangle", "oplus", "bigoplus", "ominus", "otimes",
            "bigotimes", "odot", "bigodot", "circledast", "circleddash", "circledcirc", "llbracket", "rrbracket",
            "hbar", "hslash", "mho", "dashleftarrow", "dashrightarrow", "vartriangleright", "trianglerighteq",
            "ntrianglerighteq", "ntriangleright", "vartriangleleft", "trianglelefteq", "ntrianglelefteq", "ntriangleleft",
        ] {
            if let Err(e) = set.render(&format!("$a \\{cmd} b$"), LOOK) {
                failed.push(format!("\\{cmd}: {e}"));
            }
        }
        for cmd in ["bra{x}", "ket{x}", "braket{x}", "xrightarrow{k}", "xleftarrow[a]{b}", "KaTeX"] {
            if let Err(e) = set.render(&format!("$\\{cmd}$"), LOOK) {
                failed.push(format!("\\{cmd}: {e}"));
            }
        }
        assert!(failed.is_empty(), "{failed:#?}");
    }

    /// A derivation as a researcher writes one typesets: prose with inline
    /// maths, `$$…$$`, `\[…\]` with `aligned`, an `equation` environment,
    /// `\text`, colours and accents. A broken paragraph is an error for
    /// that paragraph alone.
    #[test]
    fn a_derivation_typesets_paragraph_by_paragraph() {
        let set = Typesetter::shared();
        let ok = [
            r"The energy balance on the loop, with $\dot m$ the mass flow and 50\% heat loss:",
            r"$$\dot m c_p \Delta T = Q \quad\Rightarrow\quad \Delta T = \frac{Q}{\dot m c_p}$$",
            r"so for \textbf{small} $\dot m$ the rise is \emph{large}: $\frac{\partial T}{\partial t} = \alpha \nabla^2 T$.",
            r"\[ \begin{aligned} Q &= \dot m c_p (T_\text{out} - T_\text{in}) \\ &= 1.2\times10^3\,\mathrm{W} \end{aligned} \]",
            r"\begin{equation} E = mc^2 \end{equation}",
            r"$\color{red} x + \textcolor{blue}{y}$, $\hat{n}\cdot\vec{q}'' = -k\,\nabla T$, $\sum_{i=1}^{N} x_i^2$",
        ];
        for p in ok {
            match set.render(p, LOOK) {
                Ok(r) => assert!(r.width > 0 && r.height > 10 && r.rgba.len() == (r.width * r.height * 4) as usize, "{p}"),
                Err(e) => panic!("{p}: {e}"),
            }
        }
        assert!(set.render(r"$$\frac{1}{2", LOOK).is_err(), "an unclosed $$ is an error");
        assert!(set.render(r"$\nosuchcommand x$", LOOK).is_err());
    }

    /// Maintainer, 2026-12-21: no blinking. Drawn headless while a
    /// paragraph re-typesets and while it is half-typed: its old picture
    /// stays, no "Typesetting" text is ever drawn, and an error shows only
    /// once the body has rested.
    #[test]
    fn the_preview_does_not_blink_while_typing() {
        let ctx = egui::Context::default();
        let mut p = EquationPreview::default();
        let frame = |p: &mut EquationPreview, body: &str| -> (usize, Vec<String>) {
            let out = ctx.run_ui(egui::RawInput::default(), |ui| {
                p.ui(ui, body);
            });
            let mut texts = Vec::new();
            let mut images = 0;
            for c in &out.shapes {
                match &c.shape {
                    egui::Shape::Text(t) => texts.push(t.galley.job.text.clone()),
                    egui::Shape::Rect(r) if r.fill_texture_id() != egui::TextureId::default() => images += 1,
                    egui::Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => images += 1,
                    _ => {}
                }
            }
            (images, texts)
        };
        let good = "$$a = b$$";
        frame(&mut p, good);
        for _ in 0..400 {
            if !p.busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            frame(&mut p, good);
        }
        let (images, _) = frame(&mut p, good);
        assert_eq!(images, 1, "typeset");
        p.error_delay = std::time::Duration::from_secs(3600);
        let half = "$$a = \\frac{b$$";
        for _ in 0..50 {
            let (images, texts) = frame(&mut p, half);
            assert_eq!(images, 1, "the old picture stays while it typesets or fails");
            assert!(!texts.iter().any(|t| t.contains("Typesetting") || t.contains("missing argument")), "nothing flashes: {texts:?}");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        p.error_delay = std::time::Duration::ZERO;
        let (images, texts) = frame(&mut p, half);
        assert_eq!(images, 1);
        assert!(texts.iter().any(|t| t == "missing argument: den"), "the error once rested: {texts:?}");
    }

    /// The preview typesets on its worker, keeps a picture per paragraph,
    /// re-typesets only a changed paragraph, and drops pictures of
    /// paragraphs no longer in the body.
    #[test]
    fn the_preview_typesets_on_a_worker_and_caches_each_paragraph() {
        let mut p = EquationPreview::default();
        let body = "$$a=b$$\n\nso $c$.";
        p.update(body, LOOK);
        assert!(p.busy(), "the first frame starts a job and does not wait");
        p.settle(body, LOOK);
        assert_eq!(p.cache.len(), 2);
        assert!(p.cache.iter().all(|(_, r)| r.is_ok()));
        let body2 = "$$a=b$$\n\nso $d$.";
        p.update(body2, LOOK);
        assert_eq!(p.cache.len(), 1, "the changed paragraph's old picture is dropped");
        p.settle(body2, LOOK);
        assert_eq!(p.cache.len(), 2);
        p.update(body2, Look { width_pt: 200.0, ..LOOK });
        assert!(p.cache.is_empty(), "a new width re-typesets");
    }
}
