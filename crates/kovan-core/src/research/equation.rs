// SPDX-License-Identifier: AGPL-3.0-only
//! Written equations (maintainer, 2026-12-21): one `.tex` file format and,
//! for an equation that stands on its own, its own library folder.
//!
//! # The `.tex` file: one format for every equation KOVAN writes
//!
//! A standalone LaTeX document around the body the researcher writes
//! (prose, `$…$`, `$$…$$`): [`equation_tex`] writes it and
//! [`equation_body`] takes the body back. It compiles on its own with
//! `pdflatex`. Craft Report's Dump Results datasets (`data/<name>.tex`
//! beside `report.md`, [`super::report`]) and the mind map's equations
//! below write exactly this format, and the desktop edits both with one
//! editor (`kovan::app::equation_render::EquationEditor`).
//!
//! # A mind-map equation: an entity folder (maintainer, 2026-12-21)
//!
//! "Such equations will have their own folder structure, kovan.toml and
//! kovan.md so that we can link them up as research artefacts under the
//! same schema." Additive: a library without `equations/` is unchanged, and
//! nothing an older build reads moves.
//!
//! ```text
//! equations/<slug>/
//!   kovan.toml     kind = "equation", its title as `name`, and the
//!                  topics or projects it was added under
//!   kovan.md       one artifact (kind = "formula", id = <slug>), the
//!                  ordinary artifact schema, so relations can anchor on it;
//!                  `file` names the .tex
//!   <slug>.tex     the equation, authoritative
//! ```
//!
//! Every change is planned here as an [`EquationCommand`] through
//! [`crate::command::apply`]: a create writes three new files and never
//! overwrites; an edit replaces the `.tex` (checked against what was read)
//! and the artifact's `modified`. Nothing here reads a clock.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::artifact::literature::{
    parse_document, render_artifact_block, Artifact, ArtifactKind, ArtifactMeta, ArtifactToml, ExtraKeys,
};
use crate::classification::Classification;
use crate::workspace::DocKey;

/// The library folder that holds standalone equations.
pub const EQUATIONS_DIR: &str = "equations";

/// An equation folder's artifact document.
pub const EQUATION_DOC: &str = "kovan.md";

/// The first line of every equation file KOVAN writes.
///
/// ~~`% Written in KOVAN (Craft Report, Dump Results). …`~~ CHANGED
/// 2026-12-21 when the mind map began writing equations too; files
/// written before keep their line, and [`equation_body`] reads both.
const EQUATION_HEAD: &str = "% Written in KOVAN. Compiles on its own: pdflatex <file>.tex\n";

/// The preamble around an equation's body: a `standalone` page as wide as
/// the text (`varwidth`), with `amsmath` and `amssymb` for the maths a
/// derivation uses (maintainer, 2026-12-21: "it should be as a .tex file
/// which should compile using standard LaTeX standalone").
const EQUATION_BEGIN: &str = "\\documentclass[varwidth=40em,border=10pt]{standalone}\n\\usepackage{amsmath}\n\\usepackage{amssymb}\n\\begin{document}\n";

/// The line that ends an equation file.
const EQUATION_END: &str = "\\end{document}\n";

/// Whether `file` names a written equation: a `.tex` file (any case).
pub fn is_equation_file(file: &str) -> bool {
    file.rsplit('.').next().map(|e| e.eq_ignore_ascii_case("tex")).unwrap_or(false) && file.contains('.')
}

/// The `.tex` file for an equation whose body (prose, `$…$` and `$$…$$`)
/// is `body`: [`EQUATION_HEAD`], the standalone preamble, the body as
/// written, and `\end{document}`. [`equation_body`] takes it back.
pub fn equation_tex(body: &str) -> String {
    let mut out = String::from(EQUATION_HEAD);
    out.push_str(EQUATION_BEGIN);
    out.push_str(body.trim_end_matches('\n'));
    out.push('\n');
    out.push_str(EQUATION_END);
    out
}

/// The body of equation file `tex`: what lies between `\begin{document}`
/// and `\end{document}` (the editor shows only that). A file without
/// them, written by hand, is all body.
pub fn equation_body(tex: &str) -> String {
    let begin = "\\begin{document}";
    let end = "\\end{document}";
    let Some(b) = tex.find(begin) else {
        return tex.to_string();
    };
    let rest = &tex[b + begin.len()..];
    let rest = rest.strip_prefix("\r\n").or_else(|| rest.strip_prefix('\n')).unwrap_or(rest);
    let body = match rest.rfind(end) {
        Some(e) => &rest[..e],
        None => rest,
    };
    body.trim_end_matches(['\n', '\r']).to_string()
}

/// Equation `slug`'s folder, relative to the library root.
pub fn folder(slug: &str) -> String {
    format!("{EQUATIONS_DIR}/{slug}")
}

/// Equation `slug`'s artifact document, as a document key.
pub fn doc_key(slug: &str) -> DocKey {
    DocKey::File(format!("{EQUATIONS_DIR}/{slug}/{EQUATION_DOC}"))
}

/// Equation `slug`'s `.tex` file, as a document key.
pub fn tex_key(slug: &str) -> DocKey {
    DocKey::File(format!("{EQUATIONS_DIR}/{slug}/{slug}.tex"))
}

/// Equation `slug`'s `kovan.toml`, as a document key.
pub fn marker_key(slug: &str) -> DocKey {
    DocKey::File(format!("{EQUATIONS_DIR}/{slug}/{}", crate::entity::ENTITY_MARKER))
}

/// A slug for a title: lowercase ASCII letters and digits, runs of
/// anything else one `-`; `equation` when nothing is left.
pub fn slug(title: &str) -> String {
    let s = super::report::slug(title);
    if s.is_empty() {
        "equation".to_string()
    } else {
        s
    }
}

/// The changes to an equation folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EquationCommand {
    /// A new equation folder `equations/<slug>/`: `marker` is its
    /// `kovan.toml` text (written by the adapter, with the `toml` it
    /// always writes entities with), plus `kovan.md` and `<slug>.tex`.
    /// Refused if any of the three exists.
    Create { slug: String, title: String, body: String, marker: String, now: String },
    /// Replace the body of equation `slug`'s `.tex`, and stamp its
    /// artifact's `modified`.
    Edit { slug: String, body: String, now: String },
    /// Retitle equation `slug`: `marker` is its rewritten `kovan.toml`
    /// (the adapter sets `name`), and the artifact's heading follows. The
    /// slug, the folder and the `.tex` never change, so links keep.
    Retitle { slug: String, title: String, marker: String, now: String },
}

/// Why an equation command was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EquationError {
    /// The slug is not a plain folder name.
    BadSlug(String),
    /// A create would overwrite a file.
    Exists(String),
    /// An edit's folder has no readable equation document.
    NotAnEquation(String),
    /// Writing the artifact's TOML failed.
    Render(String),
}

impl core::fmt::Display for EquationError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadSlug(s) => write!(f, "{s:?} is not a folder name for an equation"),
            Self::Exists(p) => write!(f, "{p} exists already; nothing was overwritten"),
            Self::NotAnEquation(s) => write!(f, "{s} is not a readable equation"),
            Self::Render(m) => write!(f, "{m}"),
        }
    }
}

/// The equation document's one artifact.
fn artifact(slug: &str, title: &str, now: &str) -> Artifact {
    let mut extra = ExtraKeys::default();
    extra.0.insert("file".to_string(), toml_nostd::Value::String(format!("{slug}.tex")));
    let heading: Vec<&str> = title.split_whitespace().collect();
    let heading = if heading.is_empty() { "(untitled)".to_string() } else { heading.join(" ") };
    Artifact {
        heading,
        level: 1,
        line: 0,
        toml: ArtifactToml {
            kovan: ArtifactMeta {
                id: slug.to_string(),
                kind: ArtifactKind::Formula,
                created: now.to_string(),
                modified: now.to_string(),
                reviewed: None,
                origin: None,
                extra,
            },
            source: None,
            classification: Classification::default(),
            extraction: None,
            relation: None,
            connections: Vec::new(),
            extra: ExtraKeys::default(),
        },
        body: format!("The equation is `{slug}.tex` beside this file: a standalone LaTeX document."),
    }
}

fn render(a: &Artifact) -> Result<String, EquationError> {
    match render_artifact_block(1, &a.heading, &a.toml, &a.body) {
        Ok(t) => Ok(t),
        Err(e) => Err(EquationError::Render(e)),
    }
}

/// The equation in document `md`: its artifact, if `md` is one.
pub fn read(md: &str) -> Option<Artifact> {
    parse_document(md).artifacts.into_iter().find(|a| a.kind() == ArtifactKind::Formula)
}

/// The files a command writes: `(key, text, must_be_new)`. `current` is
/// the equation document's text, needed by [`EquationCommand::Edit`].
///
/// # Errors
///
/// [`EquationError`].
pub fn plan(current: Option<&str>, command: &EquationCommand) -> Result<Vec<(DocKey, String, bool)>, EquationError> {
    match command {
        EquationCommand::Create { slug, title, body, marker, now } => {
            if !plain(slug) {
                return Err(EquationError::BadSlug(slug.clone()));
            }
            let doc = match render(&artifact(slug, title, now)) {
                Ok(t) => t,
                Err(e) => return Err(e),
            };
            Ok(alloc::vec![
                (marker_key(slug), marker.clone(), true),
                (doc_key(slug), doc, true),
                (tex_key(slug), equation_tex(body), true),
            ])
        }
        EquationCommand::Edit { slug, body, now } => {
            if !plain(slug) {
                return Err(EquationError::BadSlug(slug.clone()));
            }
            let Some(mut a) = current.and_then(read) else {
                return Err(EquationError::NotAnEquation(slug.clone()));
            };
            a.toml.kovan.modified = now.clone();
            let doc = match render(&a) {
                Ok(t) => t,
                Err(e) => return Err(e),
            };
            Ok(alloc::vec![(doc_key(slug), doc, false), (tex_key(slug), equation_tex(body), false)])
        }
        EquationCommand::Retitle { slug, title, marker, now } => {
            if !plain(slug) {
                return Err(EquationError::BadSlug(slug.clone()));
            }
            let Some(mut a) = current.and_then(read) else {
                return Err(EquationError::NotAnEquation(slug.clone()));
            };
            a.heading = artifact(slug, title, now).heading;
            a.toml.kovan.modified = now.clone();
            let doc = match render(&a) {
                Ok(t) => t,
                Err(e) => return Err(e),
            };
            Ok(alloc::vec![(marker_key(slug), marker.clone(), false), (doc_key(slug), doc, false)])
        }
    }
}

/// A plain folder name: no separator, no `..`, not empty, not hidden.
fn plain(name: &str) -> bool {
    !name.is_empty() && name != ".." && !name.contains(['/', '\\', ':']) && !name.starts_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The file format round-trips, and a file written before 2026-12-21
    /// (the Craft Report head line) still reads.
    #[test]
    fn an_equation_file_round_trips_and_old_files_read() {
        let body = "Energy:\n\n$$E = mc^2$$";
        let tex = equation_tex(body);
        assert!(tex.starts_with("% Written in KOVAN. Compiles on its own"));
        assert_eq!(equation_body(&tex), body);
        let old = format!("% Written in KOVAN (Craft Report, Dump Results). Compiles on its own: pdflatex <file>.tex\n{EQUATION_BEGIN}{body}\n{EQUATION_END}");
        assert_eq!(equation_body(&old), body);
        assert!(is_equation_file("a.TEX") && !is_equation_file("tex"));
    }

    /// A create plans the three new files; its document is the artifact
    /// schema (a formula naming its file); an edit replaces the `.tex` and
    /// stamps `modified` only.
    #[test]
    fn an_equation_folder_is_created_and_edited() {
        let create = EquationCommand::Create {
            slug: "fick".into(),
            title: "Fick's  law".into(),
            body: "$$J = -D \\nabla c$$".into(),
            marker: "marker".into(),
            now: "2026-12-21T12:00:00Z".into(),
        };
        let files = plan(None, &create).expect("create");
        let keys: Vec<_> = files.iter().map(|(k, _, new)| (k.clone(), *new)).collect();
        assert_eq!(keys, alloc::vec![(marker_key("fick"), true), (doc_key("fick"), true), (tex_key("fick"), true)]);
        let doc = &files[1].1;
        let a = read(doc).expect("a formula artifact");
        assert_eq!((a.heading.as_str(), a.id()), ("Fick's law", "fick"));
        assert_eq!(a.toml.kovan.extra.0.get("file").and_then(|v| v.as_str()), Some("fick.tex"));
        assert_eq!(equation_body(&files[2].1), "$$J = -D \\nabla c$$");

        let edit = EquationCommand::Edit { slug: "fick".into(), body: "$$J = 0$$".into(), now: "2026-12-22T00:00:00Z".into() };
        let files = plan(Some(doc), &edit).expect("edit");
        let a2 = read(&files[0].1).expect("still a formula");
        assert_eq!((a2.toml.kovan.created.as_str(), a2.toml.kovan.modified.as_str()), ("2026-12-21T12:00:00Z", "2026-12-22T00:00:00Z"));
        assert_eq!(equation_body(&files[1].1), "$$J = 0$$");
        assert!(files.iter().all(|(_, _, new)| !new));
        assert_eq!(plan(None, &edit), Err(EquationError::NotAnEquation("fick".into())));
        let retitle = EquationCommand::Retitle { slug: "fick".into(), title: "Fick's first law".into(), marker: "m2".into(), now: "2026-12-23T00:00:00Z".into() };
        let files = plan(Some(doc), &retitle).expect("retitle");
        assert_eq!(files[0], (marker_key("fick"), "m2".to_string(), false));
        let a3 = read(&files[1].1).expect("formula");
        assert_eq!((a3.heading.as_str(), a3.id()), ("Fick's first law", "fick"));
        let bad = EquationCommand::Edit { slug: "../x".into(), body: String::new(), now: String::new() };
        assert!(matches!(plan(Some(doc), &bad), Err(EquationError::BadSlug(_))));
    }
}
