//! The library's unowned mind-map links, `mindmap/connections.toml`
//! (#285): the add and remove operations of `kovan::connections`, moved
//! here on 2026-12-15 (#2095) so they go through [`crate::command::apply`].
//!
//! The file is a table array of `{ source, target }` node ids, in the order
//! the links were made, under a fixed comment header. Reading is total: a
//! file that does not parse reads as no links, and an entry whose ids do not
//! parse is skipped, as `kovan::connections::load` always did.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

use crate::node_id::NodeId;

/// One user-made link between two nodes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    /// The node the link was made from.
    pub source: NodeId,
    /// The node it points at.
    pub target: NodeId,
}

/// The comment block written above the links.
pub const HEADER: &str = "# Kovan mind-map connections.\n\
                          #\n\
                          # One entry per link the user made between two nodes, written in the\n\
                          # direction it was made. The reverse is derived when the map is drawn,\n\
                          # so a link is never recorded twice.\n\n";

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(crate = "serde")]
struct ConnectionsFile {
    #[serde(default, rename = "connection")]
    connections: Vec<Entry>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(crate = "serde")]
struct Entry {
    source: String,
    target: String,
}

/// Every link in `text`, in file order. Total.
pub fn parse(text: &str) -> Vec<Connection> {
    let parsed: ConnectionsFile = match toml_nostd::from_str(text) {
        Ok(p) => p,
        Err(_) => ConnectionsFile::default(),
    };
    let mut out = Vec::with_capacity(parsed.connections.len());
    for e in parsed.connections {
        match (NodeId::parse(&e.source), NodeId::parse(&e.target)) {
            (Ok(source), Ok(target)) => out.push(Connection { source, target }),
            _ => {}
        }
    }
    out
}

/// The whole file for `connections`.
pub fn render(connections: &[Connection]) -> Result<String, String> {
    let file = ConnectionsFile {
        connections: connections
            .iter()
            .map(|c| Entry { source: c.source.to_string(), target: c.target.to_string() })
            .collect(),
    };
    match toml_nostd::to_string_pretty(&file) {
        Ok(body) => Ok(format!("{HEADER}{body}")),
        Err(e) => Err(e.to_string()),
    }
}

/// Whether `c` joins `a` and `b`, in either direction.
pub fn joins(c: &Connection, a: &NodeId, b: &NodeId) -> bool {
    (&c.source == a && &c.target == b) || (&c.source == b && &c.target == a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_round_trip_and_bad_entries_are_skipped() {
        let a = NodeId::parse("library:concept/a").unwrap();
        let b = NodeId::parse("library:concept/b").unwrap();
        let text = render(&[Connection { source: a.clone(), target: b.clone() }]).unwrap();
        assert!(text.starts_with(HEADER));
        let back = parse(&text);
        assert_eq!(back.len(), 1);
        assert!(joins(&back[0], &b, &a));
        assert!(parse("not toml {{{").is_empty());
        assert!(parse("[[connection]]\nsource = \"?\"\ntarget = \"?\"\n").is_empty());
    }
}
