//! Reconciling the concept map with the symbols found in source (gh:#2172,
//! stage 4). Pure: the adapter supplies the stored nodes and the current
//! symbols, and gets back the changes to apply. Nothing is deleted outright
//! while researcher content still points at it.

/// What a stored node stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Function,
    Equation,
}

/// A node already in the stored concept map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredNode {
    /// Stable identity, the symbol path for functions.
    pub id: String,
    pub kind: NodeKind,
    /// Connections (to equations, other functions) that point at this node.
    pub connections: usize,
}

/// One change to apply to the map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeChange {
    /// A symbol with no node yet.
    Add { id: String },
    /// A symbol that still exists; its node keeps its identity.
    Keep { id: String },
    /// A function that vanished but still has connections: shown as a red
    /// Missing Function placeholder, not deleted.
    Placeholder { id: String },
    /// A function that vanished with no connections.
    Remove { id: String },
}

/// Work out the changes that bring the stored map in line with `current`.
///
/// Equations are never removed here: an equation is researcher content, so
/// it is kept even when the function it sat beside has gone.
pub fn reconcile(stored: &[StoredNode], current: &[String]) -> Vec<NodeChange> {
    let mut changes = Vec::new();

    for id in current {
        if stored.iter().any(|n| &n.id == id) {
            changes.push(NodeChange::Keep { id: id.clone() });
        } else {
            changes.push(NodeChange::Add { id: id.clone() });
        }
    }

    for node in stored {
        if current.iter().any(|id| id == &node.id) {
            continue;
        }
        match node.kind {
            NodeKind::Equation => changes.push(NodeChange::Keep {
                id: node.id.clone(),
            }),
            NodeKind::Function => {
                if node.connections > 0 {
                    changes.push(NodeChange::Placeholder {
                        id: node.id.clone(),
                    });
                } else {
                    changes.push(NodeChange::Remove {
                        id: node.id.clone(),
                    });
                }
            }
        }
    }
    changes
}

/// A placeholder may be removed only once every connection that pointed at
/// it has been repaired.
pub fn placeholder_can_be_removed(broken_connections_left: usize) -> bool {
    broken_connections_left == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn func(id: &str, connections: usize) -> StoredNode {
        StoredNode {
            id: id.to_string(),
            kind: NodeKind::Function,
            connections,
        }
    }

    #[test]
    fn new_symbol_gets_a_node() {
        let changes = reconcile(&[], &["crate::a::f".to_string()]);
        assert_eq!(
            changes,
            vec![NodeChange::Add {
                id: "crate::a::f".to_string()
            }]
        );
    }

    #[test]
    fn unchanged_symbol_keeps_its_node() {
        let stored = [func("crate::a::f", 0)];
        let changes = reconcile(&stored, &["crate::a::f".to_string()]);
        assert_eq!(
            changes,
            vec![NodeChange::Keep {
                id: "crate::a::f".to_string()
            }]
        );
    }

    #[test]
    fn removed_symbol_with_connections_becomes_a_placeholder() {
        let stored = [func("crate::a::f", 2)];
        let changes = reconcile(&stored, &[]);
        assert_eq!(
            changes,
            vec![NodeChange::Placeholder {
                id: "crate::a::f".to_string()
            }]
        );
    }

    #[test]
    fn removed_symbol_without_connections_is_removed() {
        let stored = [func("crate::a::f", 0)];
        assert_eq!(
            reconcile(&stored, &[]),
            vec![NodeChange::Remove {
                id: "crate::a::f".to_string()
            }]
        );
    }

    #[test]
    fn placeholder_is_removed_only_when_all_connections_are_repaired() {
        assert!(!placeholder_can_be_removed(1));
        assert!(placeholder_can_be_removed(0));
    }

    #[test]
    fn reconciliation_does_not_cascade_delete_equations() {
        let stored = [StoredNode {
            id: "eq:navier-stokes".to_string(),
            kind: NodeKind::Equation,
            connections: 3,
        }];
        assert_eq!(
            reconcile(&stored, &[]),
            vec![NodeChange::Keep {
                id: "eq:navier-stokes".to_string()
            }]
        );
    }
}
