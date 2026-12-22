//! The implementation map's source side (gh:#2178): the functions, types and
//! methods of the mounted code repositories as [`NodeId`]s, and the calls
//! between them from Code Review's built graph.
//!
//! Source is authoritative (ADR 03): nothing here is stored. The library
//! keeps only the researcher's links, by id. Collecting reads every source
//! file, so the caller runs it on a worker.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kovan_codegen::project::discovery::discover_symbols;
use kovan_codegen::project::implementation_map::{call_edges, code_node};
use kovan_codegen::project::indices::SymbolKind;
use kovan_common::call_graph::split::CrateSlice;
use kovan_common::call_graph::CallGraphDoc;

use crate::corpus_tiers::CodeRepo;
use crate::node_id::NodeId;

/// Where one code item is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodePlace {
    /// The code repository's folder.
    pub repo_dir: PathBuf,
    /// Code Review's id for it: `path/to/file.rs::Type::name`.
    pub entry: String,
}

/// Every code item of the mounted repositories.
#[derive(Debug, Clone, Default)]
pub struct CodeIndex {
    /// By node id. Two crates can have the same module path, so an id can be
    /// in more than one place.
    pub items: BTreeMap<String, Vec<CodePlace>>,
    /// Caller and callee, by node id.
    pub calls: Vec<(NodeId, NodeId)>,
}

impl CodeIndex {
    /// Where `id` is; empty when no source has it (deleted or renamed).
    pub fn places(&self, id: &NodeId) -> &[CodePlace] {
        self.items.get(&id.to_string()).map(Vec::as_slice).unwrap_or_default()
    }

    /// The ids whose path contains `query` (any case), at most `limit`.
    pub fn search(&self, query: &str, limit: usize) -> Vec<NodeId> {
        let query = query.trim().to_lowercase().replace("::", "/");
        if query.is_empty() {
            return Vec::new();
        }
        self.items
            .keys()
            .filter(|id| id.to_lowercase().contains(&query))
            .filter_map(|id| NodeId::parse(id).ok())
            .take(limit)
            .collect()
    }
}

/// The module path of `file`, given relative to its crate's `src`.
fn module_of(file: &Path) -> Option<String> {
    let mut parts = vec!["crate".to_string()];
    for part in file.with_extension("").iter() {
        parts.push(part.to_str()?.to_string());
    }
    if matches!(parts.last().map(String::as_str), Some("lib" | "main" | "mod")) && parts.len() > 1 {
        parts.pop();
    }
    Some(parts.join("::"))
}

/// Every `.rs` file of every `src` folder under `dir`, with that folder.
fn sources(dir: &Path, src: Option<&Path>, out: &mut Vec<(PathBuf, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if name.starts_with('.') || name == "target" {
                continue;
            }
            let here = match src {
                None if name == "src" && dir.join("Cargo.toml").is_file() => Some(path.clone()),
                other => other.map(Path::to_path_buf),
            };
            sources(&path, here.as_deref(), out);
        } else if let Some(src) = src {
            if path.extension().is_some_and(|e| e == "rs") {
                out.push((path, src.to_path_buf()));
            }
        }
    }
}

/// The calls of Code Review's built graph in `repo` (empty when not built).
fn graph_calls(repo: &Path) -> CallGraphDoc {
    let mut doc = CallGraphDoc::default();
    let Ok(entries) = std::fs::read_dir(crate::code_review_data::data_dir(repo).join("graph")) else {
        return doc;
    };
    for entry in entries.flatten() {
        // `index.json` and `search.json` are not crate slices and do not parse.
        let Ok(text) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        if let Ok(slice) = serde_json::from_str::<CrateSlice>(&text) {
            doc.calls.extend(slice.calls);
        }
    }
    doc
}

/// Read the items and calls of `repos`. A file that does not parse is left
/// out.
pub fn collect(repos: &[CodeRepo]) -> CodeIndex {
    let mut index = CodeIndex::default();
    for repo in repos {
        let mut found = Vec::new();
        sources(&repo.dir, None, &mut found);
        // The repository itself may be one crate.
        found.sort();
        let mut modules = Vec::new();
        for (path, src) in found {
            let (Ok(inside), Ok(relative)) = (path.strip_prefix(&src), path.strip_prefix(&repo.dir)) else {
                continue;
            };
            let Some(module) = module_of(inside) else {
                continue;
            };
            let file = relative.to_string_lossy().replace('\\', "/");
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(discovered) = discover_symbols(&module, &text) else {
                continue;
            };
            for symbol in &discovered.symbols {
                let Some(id) = code_node(symbol) else {
                    continue;
                };
                let entry = match &symbol.kind {
                    SymbolKind::Method { owner } => format!("{file}::{owner}::{}", symbol.name),
                    _ => format!("{file}::{}", symbol.name),
                };
                let place = CodePlace { repo_dir: repo.dir.clone(), entry };
                let places = index.items.entry(id.to_string()).or_default();
                if !places.contains(&place) {
                    places.push(place);
                }
            }
            modules.push((file, module));
        }
        index.calls.extend(call_edges(&graph_calls(&repo.dir), &modules));
    }
    index.calls.sort_by_key(|(a, b)| (a.to_string(), b.to_string()));
    index.calls.dedup();
    index
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A one-crate repository: `decay` calls `Mesh::cells`, with the call
    /// written where Code Review keeps its built graph.
    pub(crate) fn repo(dir: &Path) -> CodeRepo {
        let put = |rel: &str, text: &str| {
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
            std::fs::write(path, text).expect("write");
        };
        put("Cargo.toml", "[package]\nname = \"demo\"\n");
        put("src/lib.rs", "pub mod kinetics;\npub struct Mesh;\nimpl Mesh {\n    pub fn cells(&self) {}\n}\n");
        put("src/kinetics.rs", "pub fn decay() {}\n");
        let calls = vec![kovan_common::call_graph::Call {
            from: "src/kinetics.rs::decay".to_string(),
            to: "src/lib.rs::Mesh::cells".to_string(),
            kind: kovan_common::call_graph::CallKind::Call,
            lines: vec![1],
        }];
        let slice = CrateSlice {
            schema: 1,
            krate: kovan_common::call_graph::CrateGraph { name: "demo".to_string(), dir: ".".to_string(), maturity: None, targets: Vec::new(), tests: Vec::new() },
            calls,
            module_calls: Vec::new(),
            crate_calls: Vec::new(),
            outside: Vec::new(),
            commit: None,
            site_base: None,
            files: Vec::new(),
            uses: Vec::new(),
        };
        put("target/kovan-code-review/data/graph/demo.json", &serde_json::to_string(&slice).expect("json"));
        CodeRepo { name: "demo".to_string(), rel: PathBuf::from("demo"), dir: dir.to_path_buf(), remote: None, branch: None }
    }

    #[test]
    fn code_items_are_collected_with_their_call_edges() {
        let dir = tempfile::tempdir().expect("tempdir");
        let index = collect(&[repo(dir.path())]);
        let ids: Vec<&str> = index.items.keys().map(String::as_str).collect();
        assert_eq!(ids, ["library:code/Mesh", "library:code/Mesh.cells", "library:code/kinetics/decay"]);
        let cells = NodeId::parse("library:code/Mesh.cells").expect("id");
        assert_eq!(index.places(&cells)[0].entry, "src/lib.rs::Mesh::cells");
        assert_eq!(index.calls.len(), 1, "{:?}", index.calls);
        assert_eq!(index.search("kinetics::dec", 10).len(), 1);
        assert!(index.search("", 10).is_empty());
    }
}
