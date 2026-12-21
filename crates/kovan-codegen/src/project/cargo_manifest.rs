//! Dependency rules for a generated crate's `Cargo.toml` (gh:#2174, stage 6).
//!
//! Pure text rules. Writing the manifest and searching crates.io belong to
//! the adapter. Usage detection here is textual, so it is a safety check and
//! not the compiler's authority: Cargo's resolver still decides what builds.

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
}
