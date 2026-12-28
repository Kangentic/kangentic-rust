//! What a markdown document (a README, a file preview) goes through before it is drawn.
//!
//! The caller turns markdown into a [`Node`] tree, with the HTML it holds as [`Node::Raw`] and with the
//! footnote ids unprefixed. [`document_nodes`] then does the rest, in an order that matters:
//!
//! 1. The HTML a README carries (`<p align="center">`, `<picture>`) becomes real nodes.
//! 2. Each heading gets GitHub's id for it.
//! 3. The sanitizer keeps GitHub's allowed set, and puts `user-content-` in front of every id. Headings
//!    get their ids before it so that theirs have the prefix too: a heading "Root" must not meet the
//!    app's own `#root`. The link handler adds the prefix back when it follows `#section`.
//! 4. GitHub alerts come last, because the sanitizer strips the `data-alert` they are marked with. A
//!    `<div data-alert>` written in the document never passes as one.
//!
//! The original loads this on first use, which keeps its HTML parser off the start path. There is no such
//! loader here (`markdown-document-plugins.ts`): the parser is part of the program.

mod properties;
mod raw_html;
mod sanitize;
mod slug;
mod tree;

use std::sync::LazyLock;

use regex::Regex;

use crate::markdown_alert_kinds::MarkdownAlertKind;
pub use tree::{Element, ListItem, Node, Properties, PropertyValue};

/// How deep a document may nest. The original runs out of stack near 2,000 and draws an error instead. This
/// depth takes between 512 and 768 KB of stack in an unoptimized build, and a browser engine gives 1 MB.
pub(crate) const MAX_DEPTH: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PipelineError {
    #[error("The document nests more than {MAX_DEPTH} elements deep")]
    TooDeep,
    /// Kept from the original: a tag such as `<template.x>` stops the document, with this text.
    #[error("Cannot read properties of undefined (reading 'nodeName')")]
    TemplateWithSelector,
}

/// The safe nodes to draw for a document's `nodes`.
///
/// # Errors
/// When the document nests too deep to draw, or holds a `template` tag with a class or an id in its name.
pub fn document_nodes(nodes: &[Node]) -> Result<Vec<Node>, PipelineError> {
    let mut nodes = raw_html::parse_raw_nodes(nodes)?;
    slug::add_heading_ids(&mut nodes);
    let mut nodes = sanitize::sanitize(nodes);
    mark_github_alerts(&mut nodes);
    Ok(nodes)
}

/// `[!NOTE]` and its siblings, alone on the first line of a blockquote, any case, as GitHub reads them.
static ALERT_MARKER: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^\[!([A-Za-z]+)\][ \t]*(?:\r?\n|\z)").ok());

/// Turns every blockquote that opens with an alert marker into the alert's `div`, marker removed. The
/// screen draws its icon and title from `dataAlert`.
pub fn mark_github_alerts(nodes: &mut [Node]) {
    for node in nodes {
        if let Node::Element(element) = node {
            if element.tag_name == "blockquote" {
                convert_alert(element);
            }
            mark_github_alerts(&mut element.children);
        }
    }
}

fn convert_alert(blockquote: &mut Element) {
    let first = blockquote.children.iter().position(|child| match child {
        Node::Element(_) => true,
        Node::Text { .. } => !child.is_blank_text(),
        Node::Comment { .. } | Node::Raw { .. } => false,
    });
    let Some(first) = first else { return };
    let Some(Node::Element(paragraph)) = blockquote.children.get_mut(first) else {
        return;
    };
    let Some(Node::Text { value }) = paragraph
        .children
        .first_mut()
        .filter(|_| paragraph.tag_name == "p")
    else {
        return;
    };
    let marker = ALERT_MARKER
        .as_ref()
        .and_then(|marker| marker.captures(value));
    let Some((marker, [name])) = marker.map(|marker| marker.extract()) else {
        return;
    };
    let Some(kind) = MarkdownAlertKind::from_name(&name.to_ascii_lowercase()) else {
        return;
    };
    *value = value[marker.len()..].to_owned();
    if value.is_empty() {
        paragraph.children.remove(0);
    }
    // `> [!NOTE]` on a line of its own, then a blank `>` line: the marker was the whole paragraph, so
    // nothing of it is left to show.
    if paragraph.children.iter().all(Node::is_blank_text) {
        blockquote.children.remove(first);
    }
    "div".clone_into(&mut blockquote.tag_name);
    blockquote.properties = Properties::from([("dataAlert".to_owned(), kind.name().into())]);
}
