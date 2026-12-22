//! Dependency rules for a generated crate's `Cargo.toml` (gh:#2174, stage 6).
//!
//! Pure text rules. Writing the manifest and searching crates.io belong to
//! the adapter. ~~Usage detection here is textual~~ **CHANGED 2026-12-21
//! (gh:#2185):** usage detection scans `proc_macro2` tokens, so comments and
//! string literals do not count (text is the fallback when a file does not
//! lex). It is still a safety check, not the compiler's authority: Cargo's
//! resolver decides what builds.

/// A dependency to add to a crate-local manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    pub name: String,
    pub version: String,
    pub features: Vec<String>,
}

/// Whether an edit targets the crate or the workspace root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    CrateLocal,
    Workspace,
}

/// Why a manifest edit was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    /// Workspace dependencies are shown read-only in the graphical editor.
    WorkspaceReadOnly,
    /// Some source file still uses the crate, so removing it would break the build.
    StillUsed { in_file: String },
}

/// Render one dependency line. Features are sorted so the output is stable.
pub fn render_dependency(dep: &Dependency) -> String {
    let mut features = dep.features.clone();
    features.sort();
    if features.is_empty() {
        format!("{} = \"{}\"", dep.name, dep.version)
    } else {
        let list = features
            .iter()
            .map(|f| format!("\"{f}\""))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "{} = {{ version = \"{}\", features = [{}] }}",
            dep.name, dep.version, list
        )
    }
}

/// Refuse any edit that targets the workspace root.
pub fn check_scope(scope: Scope) -> Result<(), ManifestError> {
    match scope {
        Scope::CrateLocal => Ok(()),
        Scope::Workspace => Err(ManifestError::WorkspaceReadOnly),
    }
}

/// Remove a crate only when no source file uses it. A source file "uses" a
/// crate when it names it as a path (`name::`) or in `extern crate name`.
/// Hyphens and underscores are treated alike, as Cargo does.
pub fn check_removal(name: &str, sources: &[(&str, &str)]) -> Result<(), ManifestError> {
    for (file, text) in sources {
        if uses_crate(text, name) {
            return Err(ManifestError::StillUsed {
                in_file: (*file).to_string(),
            });
        }
    }
    Ok(())
}

fn uses_crate(text: &str, name: &str) -> bool {
    let ident = name.replace('-', "_");
    match text.parse::<proc_macro2::TokenStream>() {
        Ok(stream) => tokens_use(stream, &ident),
        Err(_) => uses_crate_textually(text, name),
    }
}

/// `ident ::`, `extern crate ident` or `use ident` anywhere in the tokens.
fn tokens_use(stream: proc_macro2::TokenStream, ident: &str) -> bool {
    use proc_macro2::TokenTree;
    let tts: Vec<TokenTree> = stream.into_iter().collect();
    for (i, tt) in tts.iter().enumerate() {
        match tt {
            TokenTree::Group(g) => {
                if tokens_use(g.stream(), ident) {
                    return true;
                }
            }
            TokenTree::Ident(id) if id == ident => {
                let path = matches!((tts.get(i + 1), tts.get(i + 2)), (Some(TokenTree::Punct(a)), Some(TokenTree::Punct(b))) if a.as_char() == ':' && b.as_char() == ':');
                // Not `x::ident` after a path separator: that names something else.
                // `x::ident` names something else; a leading `::ident` is
                // the crate itself.
                let after_sep = i >= 1 && matches!(&tts[i - 1], TokenTree::Punct(p) if p.as_char() == ':') && follows_a_segment(&tts, i);
                let prev_word = match i.checked_sub(1).map(|j| &tts[j]) {
                    Some(TokenTree::Ident(p)) => p.to_string(),
                    _ => String::new(),
                };
                if (path && !after_sep) || prev_word == "crate" || prev_word == "use" {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Whether the `::` before token `i` continues a path: after a name, or
/// after the `>` of `<T as Trait>`.
fn follows_a_segment(tts: &[proc_macro2::TokenTree], i: usize) -> bool {
    use proc_macro2::TokenTree;
    let punct = |j: usize, c: char| matches!(&tts[j], TokenTree::Punct(p) if p.as_char() == c);
    match i.checked_sub(3).map(|j| (j, &tts[j])) {
        Some((_, TokenTree::Ident(id))) => !["use", "as", "return", "in", "match", "if", "while", "else", "break"].iter().any(|k| id == k),
        Some((j, TokenTree::Punct(p))) => p.as_char() == '>' && !(j >= 1 && (punct(j - 1, '-') || punct(j - 1, '='))),
        _ => false,
    }
}

fn uses_crate_textually(text: &str, name: &str) -> bool {
    let ident = name.replace('-', "_");
    let path = format!("{ident}::");
    let extern_form = format!("extern crate {ident}");
    if text.contains(&extern_form) {
        return true;
    }
    // Match `ident::` only at an identifier boundary, so `my_ident::` does
    // not count as a use of `ident`.
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(found) = text[from..].find(&path) {
        let at = from + found;
        let boundary = at == 0 || !is_ident_byte(bytes[at - 1]);
        if boundary {
            return true;
        }
        from = at + path.len();
    }
    false
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependency_line_has_version_and_features() {
        let dep = Dependency {
            name: "uom".to_string(),
            version: "0.36".to_string(),
            features: vec!["si".to_string(), "f64".to_string()],
        };
        assert_eq!(
            render_dependency(&dep),
            "uom = { version = \"0.36\", features = [\"f64\", \"si\"] }"
        );
    }

    #[test]
    fn removal_is_refused_while_source_uses_the_crate() {
        let sources = [("src/lib.rs", "let x = uom::si::f64::Length::new::<meter>(1.0);")];
        assert_eq!(
            check_removal("uom", &sources),
            Err(ManifestError::StillUsed {
                in_file: "src/lib.rs".to_string()
            })
        );
    }

    #[test]
    fn removal_is_allowed_when_no_source_uses_the_crate() {
        let sources = [("src/lib.rs", "fn f() -> f64 { 1.0 }")];
        assert_eq!(check_removal("uom", &sources), Ok(()));
    }

    #[test]
    fn a_similar_identifier_is_not_a_use() {
        let sources = [("src/lib.rs", "let x = my_uom::thing();")];
        assert_eq!(check_removal("uom", &sources), Ok(()));
    }

    #[test]
    fn workspace_dependencies_are_read_only() {
        assert_eq!(check_scope(Scope::Workspace), Err(ManifestError::WorkspaceReadOnly));
        assert_eq!(check_scope(Scope::CrateLocal), Ok(()));
    }

    #[test]
    fn a_leading_colon_path_counts_as_a_use() {
        for text in ["fn f() { ::serde::x(); }\n", "use ::serde::Serialize;\n", "fn f() { g(::serde::x) }\n", "type A = Vec<::serde::X>;\n", "fn f() { let v = ::serde::x(); }\n"] {
            assert!(check_removal("serde", &[("src/lib.rs", text)]).is_err(), "{text}");
        }
        for text in ["fn f() { a::serde::x(); }\n", "fn f() { <T as U>::serde::x(); }\n"] {
            assert_eq!(check_removal("serde", &[("src/lib.rs", text)]), Ok(()), "{text}");
        }
    }

    #[test]
    fn usage_ignores_comments_and_strings() {
        let sources = [("src/lib.rs", "// serde::Serialize was here\nfn f() -> &'static str { \"serde::x\" }\n")];
        assert_eq!(check_removal("serde", &sources), Ok(()));
        let used = [("src/lib.rs", "use serde;\n")];
        assert!(check_removal("serde", &used).is_err());
        let ext = [("src/lib.rs", "extern crate serde_json;\n")];
        assert!(check_removal("serde-json", &ext).is_err());
        let nested = [("src/lib.rs", "fn f() { let v = { serde_json::Value::Null }; }\n")];
        assert!(check_removal("serde_json", &nested).is_err());
        let other = [("src/lib.rs", "use crate::serde::x;\n")];
        assert_eq!(check_removal("serde", &other), Ok(()));
    }
}
