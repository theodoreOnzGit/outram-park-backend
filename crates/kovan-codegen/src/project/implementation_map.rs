//! The implementation map on KOVAN's concept-map identities (gh:#2178).
//!
//! Source is authoritative for which code items exist (ADR 03), so code
//! nodes are derived from discovery each time, not stored. What the library
//! stores is the researcher's links, by [`NodeId`]; each code item is
//! `library:code/<module path>/<item>` ([`NodeId::code`]). This module:
//!
//! - turns discovered symbols into code node ids ([`code_node`]);
//! - reconciles them with the code nodes the stored links name, through the
//!   pure [`super::concept_map::reconcile`] (a vanished function that still
//!   has links becomes a placeholder, never a silent deletion);
//! - reads the read-only call edges from Code Review's call graph
//!   ([`kovan_common::call_graph::CallGraphDoc`], MIR or other backend),
//!   so the map and Code Review show the same edges.
//!
//! Pure: the app supplies the links and the graph, and applies the changes.

use kovan_common::call_graph::CallGraphDoc;
use kovan_core::node_id::{EntryKind, NodeId};

use super::concept_map::{reconcile, NodeChange, NodeKind, StoredNode};
use super::indices::{Symbol, SymbolKind};

/// The node id of one discovered item; `None` if its module is not under
/// `crate`.
pub fn code_node(symbol: &Symbol) -> Option<NodeId> {
    let path = match &symbol.kind {
        SymbolKind::Method { owner } => format!("{}::{}.{}", symbol.module, owner, symbol.name),
        _ => format!("{}::{}", symbol.module, symbol.name),
    };
    NodeId::code(&path)
}

/// The changes that bring the implementation map in line with source.
///
/// `links` are the stored researcher links (either end may be a code node);
/// a code node's connection count is how many links touch it.
pub fn sync_plan(symbols: &[Symbol], links: &[(NodeId, NodeId)]) -> Vec<NodeChange> {
    let current: Vec<String> = symbols.iter().filter_map(code_node).map(|id| id.to_string()).collect();
    let mut stored: Vec<StoredNode> = Vec::new();
    for (a, b) in links {
        for end in [a, b] {
            if end.kind != EntryKind::Code {
                continue;
            }
            let id = end.to_string();
            match stored.iter_mut().find(|n| n.id == id) {
                Some(node) => node.connections += 1,
                None => stored.push(StoredNode { id, kind: NodeKind::Function, connections: 1 }),
            }
        }
    }
    reconcile(&stored, &current)
}

/// Read-only call edges between code nodes, from a Code Review call graph.
///
/// A graph function id is `<file>::<name>` or `<file>::<Type>::<name>`;
/// `files` maps each graph file to its module path (`("src/kinetics.rs",
/// "crate::kinetics")`). Calls whose ends are in an unmapped file are left
/// out, never guessed. Edges are deduplicated and sorted.
pub fn call_edges(doc: &CallGraphDoc, files: &[(String, String)]) -> Vec<(NodeId, NodeId)> {
    let node_of = |fn_id: &str| -> Option<NodeId> {
        let (file, rest) = fn_id.split_once(".rs::")?;
        let file = format!("{file}.rs");
        let module = &files.iter().find(|(f, _)| *f == file)?.1;
        let rest = rest.split('#').next()?;
        let path = match rest.rsplit_once("::") {
            Some((owner, name)) => format!("{module}::{owner}.{name}"),
            None => format!("{module}::{rest}"),
        };
        NodeId::code(&path)
    };
    let mut edges: Vec<(NodeId, NodeId)> = doc
        .calls
        .iter()
        .filter_map(|c| match (node_of(&c.from), node_of(&c.to)) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        })
        .collect();
    edges.sort_by_key(|(a, b)| (a.to_string(), b.to_string()));
    edges.dedup();
    edges
}

#[cfg(test)]
mod tests {
    use super::*;
    use kovan_common::call_graph::{Call, CallKind};

    fn sym(module: &str, name: &str, kind: SymbolKind) -> Symbol {
        Symbol { name: name.to_string(), module: module.to_string(), kind }
    }

    fn id(s: &str) -> NodeId {
        match NodeId::parse(s) {
            Ok(id) => id,
            Err(e) => panic!("bad id {s}: {e:?}"),
        }
    }

    #[test]
    fn every_function_struct_enum_and_method_gets_a_code_node() {
        let got: Vec<String> = [
            sym("crate::kinetics", "decay", SymbolKind::FreeFunction),
            sym("crate::mesh", "Mesh", SymbolKind::Struct),
            sym("crate::mesh", "cells", SymbolKind::Method { owner: "Mesh".to_string() }),
            sym("crate::mesh::inner", "Kind", SymbolKind::Enum),
        ]
        .iter()
        .filter_map(code_node)
        .map(|n| n.to_string())
        .collect();
        assert_eq!(
            got,
            ["library:code/kinetics/decay", "library:code/mesh/Mesh", "library:code/mesh/Mesh.cells", "library:code/mesh/inner/Kind"]
        );
    }

    #[test]
    fn a_vanished_linked_function_becomes_a_placeholder_not_a_deletion() {
        let symbols = [sym("crate::kinetics", "decay", SymbolKind::FreeFunction), sym("crate::kinetics", "fresh", SymbolKind::FreeFunction)];
        let links = [
            (id("library:code/kinetics/decay"), id("library:equation/bateman")),
            (id("library:code/kinetics/gone"), id("library:equation/bateman")),
            (id("library:concept/fuel"), id("library:literature/wang2018")),
        ];
        let plan = sync_plan(&symbols, &links);
        assert!(plan.contains(&NodeChange::Keep { id: "library:code/kinetics/decay".to_string() }));
        assert!(plan.contains(&NodeChange::Add { id: "library:code/kinetics/fresh".to_string() }));
        assert!(plan.contains(&NodeChange::Placeholder { id: "library:code/kinetics/gone".to_string() }));
        assert!(!plan.iter().any(|c| matches!(c, NodeChange::Remove { .. })), "nothing with links is removed");
        assert!(!plan.iter().any(|c| format!("{c:?}").contains("concept/fuel")), "non-code links are untouched");
    }

    #[test]
    fn call_edges_come_from_the_code_review_graph_and_skip_unmapped_files() {
        let call = |from: &str, to: &str| Call { from: from.to_string(), to: to.to_string(), kind: CallKind::Call, lines: vec![1] };
        let doc = CallGraphDoc {
            calls: vec![
                call("src/kinetics.rs::decay", "src/mesh.rs::Mesh::cells"),
                call("src/kinetics.rs::decay", "src/mesh.rs::Mesh::cells"),
                call("src/kinetics.rs::decay", "src/other.rs::f"),
            ],
            ..Default::default()
        };
        let files = [("src/kinetics.rs".to_string(), "crate::kinetics".to_string()), ("src/mesh.rs".to_string(), "crate::mesh".to_string())];
        let edges: Vec<(String, String)> = call_edges(&doc, &files).iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        assert_eq!(edges, [("library:code/kinetics/decay".to_string(), "library:code/mesh/Mesh.cells".to_string())]);
    }
}
