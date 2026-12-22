//! Writing dependency decisions into a crate's `Cargo.toml` (gh:#2185).
//!
//! Line-based and pure: only the one dependency line in `[dependencies]`
//! changes, so comments, other tables and spacing are kept byte for byte.
//! Each edit is a [`Transaction`] for the shared session. A crate the
//! workspace root declares is always taken as `name.workspace = true`
//! (one version of every dependency, workspace-wide). Fetching versions
//! from crates.io is network and opt-in, in the app; [`select_version`]
//! chooses from the list it is given.

use kovan_core::source_transaction::{FileEdit, Transaction};

use super::cargo_manifest::{check_removal, render_dependency, Dependency, ManifestError};
use super::std_gate::{std_lines, strip_std_entries, with_std_entry, StdUse};

/// Why a manifest edit was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    Manifest(ManifestError),
    /// No `[dependencies]` line names this crate.
    NotADependency { name: String },
    /// The `[features]` table still names this crate.
    UsedByFeature { feature: String },
}

const TABLE: &str = "[dependencies]";

fn key_of(line: &str) -> Option<String> {
    let t = line.trim_start();
    if t.starts_with('#') || t.starts_with('[') {
        return None;
    }
    let end = t.find(|c: char| c == '=' || c == '.' || c.is_whitespace())?;
    let key = t[..end].trim_matches('"');
    if key.is_empty() {
        None
    } else {
        Some(key.replace('-', "_"))
    }
}

/// Byte spans `(start, end_including_newline)` of `[dependencies]` lines.
fn lines_with_spans(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut at = 0;
    for piece in text.split_inclusive('\n') {
        out.push((at, at + piece.len()));
        at += piece.len();
    }
    out
}

/// `(table header line index, index after its last line)` of `[dependencies]`.
fn table(text: &str) -> Option<(usize, usize)> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let start = lines.iter().position(|l| l.trim() == TABLE)?;
    let mut end = lines.len();
    for (i, l) in lines.iter().enumerate().skip(start + 1) {
        if l.trim_start().starts_with('[') {
            end = i;
            break;
        }
    }
    Some((start, end))
}

fn dep_line(text: &str, name: &str) -> Option<(usize, usize)> {
    let want = name.replace('-', "_");
    let (start, end) = table(text)?;
    let spans = lines_with_spans(text);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    (start + 1..end).find(|&i| key_of(lines[i]).as_deref() == Some(want.as_str())).map(|i| spans[i])
}

/// The line for `dep`: `name.workspace = true` when the workspace declares it.
pub fn line_for(dep: &Dependency, workspace_declares: bool) -> String {
    if workspace_declares {
        if dep.features.is_empty() {
            format!("{}.workspace = true", dep.name)
        } else {
            let mut f = dep.features.clone();
            f.sort();
            let list: Vec<String> = f.iter().map(|x| format!("\"{x}\"")).collect();
            format!("{} = {{ workspace = true, features = [{}] }}", dep.name, list.join(", "))
        }
    } else {
        render_dependency(dep)
    }
}

/// Add `dep`, or replace its existing line.
pub fn set_dependency(path: &str, text: &str, dep: &Dependency, workspace_declares: bool) -> Transaction {
    set_dependency_std(path, text, dep, workspace_declares, StdUse::Plain)
}

/// [`set_dependency`], also saying what the crate's `std` feature does with
/// it.
pub fn set_dependency_std(path: &str, text: &str, dep: &Dependency, workspace_declares: bool, std_use: StdUse) -> Transaction {
    let (line, entry) = std_lines(dep, workspace_declares, std_use);
    let after = match dep_line(text, &dep.name) {
        Some((s, e)) => {
            let nl = if text[s..e].ends_with('\n') { "\n" } else { "" };
            format!("{}{}{}{}", &text[..s], line, nl, &text[e..])
        }
        None => match table(text) {
            Some((start, end)) => {
                let spans = lines_with_spans(text);
                // After the last non-blank line of the table.
                let lines: Vec<&str> = text.split_inclusive('\n').collect();
                let last = (start..end).rev().find(|&i| !lines[i].trim().is_empty()).unwrap_or(start);
                let at = spans[last].1;
                let lead = if text[..at].ends_with('\n') { "" } else { "\n" };
                format!("{}{}{}\n{}", &text[..at], lead, line, &text[at..])
            }
            None => {
                let sep = if text.is_empty() || text.ends_with("\n\n") {
                    ""
                } else if text.ends_with('\n') {
                    "\n"
                } else {
                    "\n\n"
                };
                format!("{text}{sep}{TABLE}\n{line}\n")
            }
        },
    };
    let after = match entry {
        Some(entry) => with_std_entry(&after, &entry),
        None => after,
    };
    Transaction::new("Set dependency", vec![FileEdit::new(path, Some(text), Some(&after))])
}

/// One entry of the crate's `[dependencies]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    /// The line, or the table header, as written.
    pub written: String,
    /// Written as its own `[dependencies.name]` table: edited in the source.
    pub own_table: bool,
}

/// The crate's dependencies, in the order written.
pub fn list_dependencies(manifest: &str) -> Vec<Listed> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in manifest.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            inside = t == TABLE;
            if let Some(name) = t.strip_prefix("[dependencies.").and_then(|r| r.strip_suffix(']')) {
                out.push(Listed { name: name.trim_matches('"').to_string(), written: t.to_string(), own_table: true });
            }
            continue;
        }
        if inside && key_of(line).is_some() {
            let end = t.find(|c: char| c == '=' || c == '.' || c.is_whitespace()).unwrap_or(t.len());
            out.push(Listed { name: t[..end].trim_matches('"').to_string(), written: t.to_string(), own_table: false });
        }
    }
    out
}

/// The `[features]` entry naming `name` as `dep:name`, `name/…` or `name`.
fn feature_using(manifest: &str, name: &str) -> Option<String> {
    let mut inside = false;
    let mut feature = String::new();
    for line in manifest.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            inside = t == "[features]";
            continue;
        }
        if !inside || t.starts_with('#') {
            continue;
        }
        if let Some((key, _)) = t.split_once('=') {
            feature = key.trim().trim_matches('"').to_string();
        }
        // Every other quoted piece is inside quotes.
        let uses = t.split('"').skip(1).step_by(2).any(|value| {
            let value = value.strip_prefix("dep:").unwrap_or(value);
            let value = value.split(['/', '?']).next().unwrap_or(value);
            value == name
        });
        if uses {
            return Some(feature);
        }
    }
    None
}

/// Whether `name` can be removed: no source file and no feature names it.
/// `sources` must include tests, examples and build scripts.
pub fn removable(manifest: &str, name: &str, sources: &[(&str, &str)]) -> Result<(), EditError> {
    match check_removal(name, sources) {
        Ok(()) => {}
        Err(e) => return Err(EditError::Manifest(e)),
    }
    // The crate's own `std` entries go with the dependency.
    match feature_using(&strip_std_entries(manifest, name), name) {
        Some(feature) => Err(EditError::UsedByFeature { feature }),
        None => Ok(()),
    }
}

/// Remove the dependency `name`, refused unless [`removable`].
pub fn remove_dependency(path: &str, text: &str, name: &str, sources: &[(&str, &str)]) -> Result<Transaction, EditError> {
    match removable(text, name, sources) {
        Ok(()) => {}
        Err(e) => return Err(e),
    }
    match dep_line(text, name) {
        Some((s, e)) => {
            let after = strip_std_entries(&format!("{}{}", &text[..s], &text[e..]), name);
            Ok(Transaction::new("Remove dependency", vec![FileEdit::new(path, Some(text), Some(&after))]))
        }
        None => Err(EditError::NotADependency { name: name.to_string() }),
    }
}

/// Whether the workspace root manifest declares `name` in
/// `[workspace.dependencies]`.
pub fn workspace_declares(root_manifest: &str, name: &str) -> bool {
    let want = name.replace('-', "_");
    let mut inside = false;
    for line in root_manifest.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            inside = t == "[workspace.dependencies]";
            continue;
        }
        if inside && key_of(line).as_deref() == Some(want.as_str()) {
            return true;
        }
    }
    false
}

/// One published version: its number and whether it was yanked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub version: String,
    pub yanked: bool,
}

fn numeric(v: &str) -> Option<Vec<u64>> {
    v.split('.').map(|p| p.parse::<u64>().ok()).collect()
}

/// The newest stable, unyanked version; pre-releases (`-`) and build
/// metadata (`+`) are skipped. `None` when there is none.
pub fn select_version(versions: &[Published]) -> Option<String> {
    let mut best: Option<(Vec<u64>, &str)> = None;
    for p in versions {
        if p.yanked || p.version.contains('-') || p.version.contains('+') {
            continue;
        }
        if let Some(n) = numeric(&p.version) {
            let better = match &best {
                Some((b, _)) => n > *b,
                None => true,
            };
            if better {
                best = Some((n, &p.version));
            }
        }
    }
    best.map(|(_, v)| v.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn removing_a_dependency_strips_its_std_entries() {
        let m = "[dependencies]\nplot = { version = \"1\", optional = true }\n\n[features]\nstd = [\"dep:plot\", \"uom/std\"]\nfancy = []\n";
        match super::remove_dependency("Cargo.toml", m, "plot", &[]) {
            Ok(tx) => assert_eq!(tx.edits[0].after.as_deref(), Some("[dependencies]\n\n[features]\nstd = [\"uom/std\"]\nfancy = []\n")),
            Err(e) => panic!("{e:?}"),
        }
        let kept = m.replace("fancy = []", "fancy = [\"dep:plot\"]");
        assert_eq!(super::removable(&kept, "plot", &[]), Err(super::EditError::UsedByFeature { feature: "fancy".to_string() }));
    }

    #[test]
    fn dependencies_are_listed_and_a_feature_keeps_one() {
        let m = "[package]\nname = \"a\"\n\n[dependencies]\n# note\nuom = \"0.38\"\nserde.workspace = true\nnd = { version = \"1\", optional = true }\n\n[dependencies.ndarray]\nversion = \"0.16\"\n\n[features]\nfast = [\n    \"dep:nd\",\n]\n";
        let names: Vec<(String, bool)> = super::list_dependencies(m).into_iter().map(|d| (d.name, d.own_table)).collect();
        assert_eq!(names, [("uom".to_string(), false), ("serde".to_string(), false), ("nd".to_string(), false), ("ndarray".to_string(), true)]);
        assert_eq!(super::removable(m, "nd", &[]), Err(super::EditError::UsedByFeature { feature: "fast".to_string() }));
        assert_eq!(super::removable(m, "uom", &[]), Ok(()));
        assert!(super::removable(m, "uom", &[("tests/t.rs", "use uom::si::f64::Power;")]).is_err());
    }

    use super::*;

    const MANIFEST: &str = "[package]\nname = \"demo\" # the crate\n\n[dependencies]\n# units\nuom = \"0.36\"\n\n[dev-dependencies]\ntempfile = \"3\"\n";

    fn dep(name: &str, version: &str) -> Dependency {
        Dependency { name: name.to_string(), version: version.to_string(), features: Vec::new() }
    }

    fn after(tx: &Transaction) -> String {
        match &tx.edits[0].after {
            Some(t) => t.clone(),
            None => panic!("no text"),
        }
    }

    #[test]
    fn adding_a_dependency_keeps_every_other_byte() {
        let out = after(&set_dependency("Cargo.toml", MANIFEST, &dep("libm", "0.2"), false));
        assert_eq!(out, MANIFEST.replace("uom = \"0.36\"\n", "uom = \"0.36\"\nlibm = \"0.2\"\n"));
        let bare = "[package]\nname = \"x\"\n";
        assert_eq!(after(&set_dependency("Cargo.toml", bare, &dep("libm", "0.2"), false)), "[package]\nname = \"x\"\n\n[dependencies]\nlibm = \"0.2\"\n");
    }

    #[test]
    fn replacing_a_dependency_changes_only_its_line() {
        let out = after(&set_dependency("Cargo.toml", MANIFEST, &dep("uom", "0.37"), false));
        assert_eq!(out, MANIFEST.replace("uom = \"0.36\"", "uom = \"0.37\""));
    }

    #[test]
    fn removal_is_refused_while_the_crate_is_used() {
        let used = [("src/lib.rs", "use uom::si::f64::Length;\n")];
        assert!(matches!(remove_dependency("Cargo.toml", MANIFEST, "uom", &used), Err(EditError::Manifest(_))));
        let unused = [("src/lib.rs", "fn f() {}\n")];
        match remove_dependency("Cargo.toml", MANIFEST, "uom", &unused) {
            Ok(tx) => assert_eq!(after(&tx), MANIFEST.replace("uom = \"0.36\"\n", "")),
            Err(e) => panic!("{e:?}"),
        }
        // `tempfile` is a dev-dependency, not in `[dependencies]`.
        assert_eq!(remove_dependency("Cargo.toml", MANIFEST, "tempfile", &unused), Err(EditError::NotADependency { name: "tempfile".to_string() }));
    }

    #[test]
    fn a_workspace_dependency_is_taken_as_workspace_true() {
        let root = "[workspace]\nmembers = []\n\n[workspace.dependencies]\nlibm = \"0.2\"\n";
        assert!(workspace_declares(root, "libm"));
        assert!(!workspace_declares(root, "members"));
        let out = after(&set_dependency("Cargo.toml", MANIFEST, &dep("libm", "9.9"), workspace_declares(root, "libm")));
        assert!(out.contains("libm.workspace = true\n") && !out.contains("9.9"));
        let mut d = dep("uom", "");
        d.features = vec!["si".to_string(), "f64".to_string()];
        assert_eq!(line_for(&d, true), "uom = { workspace = true, features = [\"f64\", \"si\"] }");
    }

    #[test]
    fn version_selection_picks_the_newest_stable_unyanked() {
        let v = |s: &str, y: bool| Published { version: s.to_string(), yanked: y };
        let list = [v("1.2.0", false), v("1.10.0", false), v("2.0.0-rc.1", false), v("1.11.0", true)];
        assert_eq!(select_version(&list), Some("1.10.0".to_string()));
        assert_eq!(select_version(&[v("0.1.0-alpha", false)]), None);
    }
}
