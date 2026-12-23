// SPDX-License-Identifier: AGPL-3.0-only

//! A small XML element tree, enough for OpenMC's input files: elements,
//! attributes, text, comments and the prolog. No namespaces, CDATA or DTD.
//! Unlike [`crate::vv::lct008`]'s tag search it keeps every attribute and
//! child, which is what lets the reader refuse the ones it does not know.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use super::XmlError;

/// One element.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Node {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Node>,
    pub text: String,
}

impl Node {
    /// An attribute, or else the text of the child element of the same name:
    /// OpenMC accepts either (`get_node_value`, `src/xml_interface.cpp`).
    pub fn field(&self, name: &str) -> Option<&str> {
        if let Some((_, value)) = self.attributes.iter().find(|(k, _)| k == name) {
            return Some(value.trim());
        }
        self.children.iter().find(|c| c.name == name).map(|c| c.text.trim())
    }

    pub fn required(&self, name: &str) -> Result<&str, XmlError> {
        match self.field(name) {
            Some(value) => Ok(value),
            None => Err(XmlError::Invalid(format!("<{}> has no `{name}`", self.name))),
        }
    }

    pub fn each<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// Refuse any attribute or child element not listed.
    pub fn only(&self, known: &[&str]) -> Result<(), XmlError> {
        let names = self.attributes.iter().map(|(k, _)| k.as_str());
        for name in names.chain(self.children.iter().map(|c| c.name.as_str())) {
            if !known.contains(&name) {
                return Err(XmlError::Unsupported(format!("<{}> `{name}`", self.name)));
            }
        }
        Ok(())
    }
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn syntax(what: &str) -> XmlError {
    XmlError::Syntax(what.to_string())
}

/// Parse a document and return its root element.
pub(super) fn parse(xml: &str) -> Result<Node, XmlError> {
    // The stack's first entry holds the document itself.
    let mut stack = Vec::new();
    stack.push(Node::default());
    let mut rest = xml;
    while let Some(open) = rest.find('<') {
        if let Some(top) = stack.last_mut() {
            top.text.push_str(&unescape(&rest[..open]));
        }
        rest = &rest[open..];
        let skip = [("<!--", "-->"), ("<?", "?>")];
        if let Some((start, end)) = skip.iter().find(|(start, _)| rest.starts_with(start)) {
            match rest[start.len()..].find(end) {
                Some(at) => rest = &rest[start.len() + at + end.len()..],
                None => return Err(syntax("unterminated comment or prolog")),
            }
            continue;
        }
        // The closing `>`, skipping any inside a quoted attribute.
        let mut quote = None;
        let mut close = None;
        for (i, c) in rest.char_indices() {
            match quote {
                Some(q) if c == q => quote = None,
                Some(_) => {}
                None if c == '"' || c == '\'' => quote = Some(c),
                None if c == '>' => {
                    close = Some(i);
                    break;
                }
                None => {}
            }
        }
        let Some(close) = close else {
            return Err(syntax("unterminated tag"));
        };
        let tag = &rest[1..close];
        rest = &rest[close + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            let Some(done) = stack.pop() else {
                return Err(syntax("unmatched closing tag"));
            };
            if done.name != name.trim() {
                return Err(XmlError::Syntax(format!("<{}> closed by </{name}>", done.name)));
            }
            match stack.last_mut() {
                Some(parent) => parent.children.push(done),
                None => return Err(syntax("unmatched closing tag")),
            }
            continue;
        }
        let empty = tag.ends_with('/');
        let tag = tag.strip_suffix('/').unwrap_or(tag);
        let end = tag.find(char::is_whitespace).unwrap_or(tag.len());
        let mut node = Node { name: tag[..end].to_string(), ..Node::default() };
        let mut left = tag[end..].trim_start();
        while !left.is_empty() {
            let Some(equals) = left.find('=') else {
                return Err(XmlError::Syntax(format!("<{}>: attribute without `=`", node.name)));
            };
            let key = left[..equals].trim().to_string();
            let value = left[equals + 1..].trim_start();
            let Some(q) = value.chars().next().filter(|&c| c == '"' || c == '\'') else {
                return Err(XmlError::Syntax(format!("<{}>: unquoted `{key}`", node.name)));
            };
            let Some(length) = value[1..].find(q) else {
                return Err(XmlError::Syntax(format!("<{}>: unterminated `{key}`", node.name)));
            };
            node.attributes.push((key, unescape(&value[1..1 + length])));
            left = value[length + 2..].trim_start();
        }
        if empty {
            match stack.last_mut() {
                Some(parent) => parent.children.push(node),
                None => return Err(syntax("element outside the document")),
            }
        } else {
            stack.push(node);
        }
    }
    match (stack.pop(), stack.is_empty()) {
        (Some(mut document), true) if document.children.len() == 1 => {
            match document.children.pop() {
                Some(root) => Ok(root),
                None => Err(syntax("no root element")),
            }
        }
        (Some(document), true) => Err(XmlError::Syntax(format!(
            "{} root elements",
            document.children.len()
        ))),
        _ => Err(syntax("unclosed element")),
    }
}
