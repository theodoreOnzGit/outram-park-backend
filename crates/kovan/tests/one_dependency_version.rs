// SPDX-License-Identifier: AGPL-3.0-only
//! **One version of every dependency, workspace wide** — the root
//! `AGENTS.md` hard rule (maintainer, 2026-12-17: "as far as possible, one
//! version of dependency/consistent set of dependencies workspace wide to
//! avoid dependency hell"), pinned so it cannot drift back silently.
//!
//! # What it checks
//!
//! 1. **No member picks its own version.** In every member's
//!    `Cargo.toml`, every entry of `[dependencies]`, `[dev-dependencies]`
//!    and `[build-dependencies]` (also under `[target.'…'.…]`) is either
//!    `workspace = true` (it may add features or `optional`) or a `path`
//!    dependency on another member. A bare `"1.2"` or a table with a
//!    `version` and no `path` is a violation.
//! 2. **An alias names the same version as its original.** A root entry
//!    `x-nostd = { package = "x", version = … }` must carry the same
//!    version string as the root's `x`, except the exceptions in
//!    [`ALIAS_EXCEPTIONS`], each with its reason.
//!
//! **Result (2026-12-17):** passes. Before this change `kovan`,
//! `kovan-review` and `dhoby-ghaut` declared `kopitiam-pdf`,
//! `kopitiam-tokenizer` and `kopitiam-semantic` crate-locally; they now
//! inherit them. The one alias exception is `toml` 0.8 / `toml-nostd` 0.9.

use std::path::PathBuf;

/// Alias pairs allowed to differ, as (alias, reason).
///
/// `toml-nostd` is 0.9 (the version with a `no_std` build, for
/// `kovan-core`), while `toml` stays 0.8: kovan-notes writes entity files
/// with it, and moving it changes bytes on disk in the researcher's
/// library, which needs the maintainer's approval (root `AGENTS.md`).
const ALIAS_EXCEPTIONS: [(&str, &str); 1] = [("toml-nostd", "toml 0.8 writes research files; aligning needs maintainer approval")];

const DEPENDENCY_TABLES: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];

fn workspace_root() -> PathBuf {
    match dunce::canonicalize(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")) {
        Ok(root) => root,
        Err(error) => panic!("the workspace root must resolve: {error}"),
    }
}

fn read_toml(path: &PathBuf) -> toml::Table {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => panic!("{} must be readable: {error}", path.display()),
    };
    match text.parse::<toml::Table>() {
        Ok(table) => table,
        Err(error) => panic!("{} must parse: {error}", path.display()),
    }
}

/// Why one dependency entry breaks rule 1, or `None` when it keeps it.
fn entry_violation(value: &toml::Value) -> Option<&'static str> {
    match value {
        toml::Value::String(_) => Some("a bare version string"),
        toml::Value::Table(table) => {
            let inherited = matches!(table.get("workspace"), Some(toml::Value::Boolean(true)));
            if inherited || table.contains_key("path") {
                None
            } else {
                Some("a version not taken from the workspace")
            }
        }
        _ => Some("an entry that is neither a string nor a table"),
    }
}

/// Every rule-1 violation in one dependency table, as "member: [table] name (why)".
fn table_violations(member: &str, label: &str, table: Option<&toml::Value>, out: &mut Vec<String>) {
    if let Some(toml::Value::Table(entries)) = table {
        for (name, value) in entries {
            if let Some(why) = entry_violation(value) {
                out.push(format!("{member}: [{label}] {name} ({why})"));
            }
        }
    }
}

fn member_violations(member: &str, manifest: &toml::Table) -> Vec<String> {
    let mut out = Vec::new();
    for kind in DEPENDENCY_TABLES {
        table_violations(member, kind, manifest.get(kind), &mut out);
    }
    if let Some(toml::Value::Table(targets)) = manifest.get("target") {
        for (cfg, target) in targets {
            if let toml::Value::Table(target) = target {
                for kind in DEPENDENCY_TABLES {
                    table_violations(member, &format!("target.{cfg}.{kind}"), target.get(kind), &mut out);
                }
            }
        }
    }
    out
}

fn version_of(value: &toml::Value) -> Option<String> {
    match value {
        toml::Value::String(version) => Some(version.clone()),
        toml::Value::Table(table) => match table.get("version") {
            Some(toml::Value::String(version)) => Some(version.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// Every rule-2 violation among the root's `[workspace.dependencies]`.
fn alias_violations(dependencies: &toml::Table) -> Vec<String> {
    let mut out = Vec::new();
    for (alias, value) in dependencies {
        let package = match value.get("package") {
            Some(toml::Value::String(package)) => package,
            _ => continue,
        };
        let Some(original) = dependencies.get(package) else { continue };
        if ALIAS_EXCEPTIONS.iter().any(|(name, _)| name == alias) {
            continue;
        }
        let (alias_version, original_version) = (version_of(value), version_of(original));
        if alias_version != original_version {
            out.push(format!("{alias} = {alias_version:?} but {package} = {original_version:?}"));
        }
    }
    out
}

fn workspace_dependencies(root_manifest: &toml::Table) -> toml::Table {
    match root_manifest.get("workspace").and_then(|w| w.get("dependencies")) {
        Some(toml::Value::Table(table)) => table.clone(),
        _ => panic!("the root Cargo.toml must have [workspace.dependencies]"),
    }
}

#[test]
fn no_member_picks_its_own_dependency_version() {
    let root = workspace_root();
    let root_manifest = read_toml(&root.join("Cargo.toml"));
    let members = match root_manifest.get("workspace").and_then(|w| w.get("members")) {
        Some(toml::Value::Array(members)) => members.clone(),
        _ => panic!("the root Cargo.toml must list [workspace] members"),
    };
    assert!(members.len() > 50, "expected the whole workspace, found {} members", members.len());
    let mut violations = Vec::new();
    for member in &members {
        let Some(member) = member.as_str() else { panic!("a member path must be a string") };
        let manifest = read_toml(&root.join(member).join("Cargo.toml"));
        violations.extend(member_violations(member, &manifest));
    }
    assert!(
        violations.is_empty(),
        "declare these in the root [workspace.dependencies] and inherit them with `workspace = true` \
         (root AGENTS.md, \"One version of every dependency\"):\n{}",
        violations.join("\n")
    );
}

#[test]
fn an_alias_names_the_same_version_as_its_original() {
    let root_manifest = read_toml(&workspace_root().join("Cargo.toml"));
    let violations = alias_violations(&workspace_dependencies(&root_manifest));
    assert!(violations.is_empty(), "alias versions differ (root AGENTS.md):\n{}", violations.join("\n"));
}

/// The checks can fail: a crate-local version and a drifted alias are caught.
#[test]
fn the_checks_catch_a_local_version_and_a_drifted_alias() {
    let member: toml::Table = match "[dependencies]\nserde = \"1\"\nuom = { workspace = true, features = [\"si\"] }\npetir = { path = \"../petir\", version = \"0.1\" }\n[target.'cfg(unix)'.dev-dependencies]\nzip = { version = \"2\" }\n".parse() {
        Ok(table) => table,
        Err(error) => panic!("the fixture must parse: {error}"),
    };
    let found = member_violations("crates/x", &member);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.iter().any(|v| v.contains("serde")) && found.iter().any(|v| v.contains("zip")), "{found:?}");

    let root: toml::Table = match "a = \"1.0\"\na-nostd = { package = \"a\", version = \"1.1\" }\ntoml = \"0.8\"\ntoml-nostd = { package = \"toml\", version = \"0.9\" }\n".parse() {
        Ok(table) => table,
        Err(error) => panic!("the fixture must parse: {error}"),
    };
    let found = alias_violations(&root);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("a-nostd"), "{found:?}");
}
