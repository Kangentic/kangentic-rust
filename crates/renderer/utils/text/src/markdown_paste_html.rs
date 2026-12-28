//! Pasted HTML as markdown: the npm packages `turndown` 7.2.5 and `turndown-plugin-gfm` 1.0.2 with the
//! options the original gives them (`#` headings, fenced code).
//!
//! Both are MIT, Copyright (c) 2017 Dom Christie. [`collapse_whitespace`] comes, through turndown, from
//! `collapse-whitespace`, MIT, Copyright (c) 2014 Luc Thevenard. Their license:
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy of this software and
//! associated documentation files (the "Software"), to deal in the Software without restriction, including
//! without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the
//! following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all copies or substantial
//! portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT
//! LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO
//! EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
//! IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR
//! THE USE OR OTHER DEALINGS IN THE SOFTWARE.

use std::sync::LazyLock;

use html5ever::tendril::TendrilSink;
use html5ever::tree_builder::TreeBuilderOpts;
use html5ever::{Attribute, ParseOpts, ns, parse_document};
use kangentic_shared_domain::js::{trim, trim_end};
use kangentic_shared_types::Number;
use regex::Regex;

use crate::html_tree::{DOCUMENT, Kind, Sink, Slot};
use crate::js::{is_line_break, is_space, number, pattern};

/// How deep pasted HTML may nest. The original has no such limit: its browser puts everything past 511 levels
/// beside the deepest element, and converts that.
const MAX_DEPTH: usize = 2_000;

/// Why pasted HTML stays plain text. The original fails in the same places, apart from [`Self::TooDeep`], and
/// its caller then pastes the clipboard's plain text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PasteError {
    #[error("The pasted HTML has a table with no rows")]
    TableWithNoRows,
    #[error("The pasted HTML has text between the cells of a table's heading")]
    TextBetweenHeadingCells,
    #[error("The pasted HTML nests more than {MAX_DEPTH} elements deep")]
    TooDeep,
    #[error("The pasted HTML leaves no page to read")]
    NoPage,
}

/// `html` as markdown.
///
/// # Errors
/// When the HTML cannot be converted. The caller pastes the plain text instead.
pub fn convert_html_to_markdown(html: &str) -> Result<String, PasteError> {
    if html.is_empty() {
        return Ok(String::new());
    }
    let options = ParseOpts {
        tree_builder: TreeBuilderOpts {
            scripting_enabled: false,
            ..TreeBuilderOpts::default()
        },
        ..ParseOpts::default()
    };
    // One element around it all, for a parser sorts what it reads into a head and a body.
    let sink = parse_document(Sink::new(), options).one(format!(
        r#"<x-turndown id="turndown-root">{html}</x-turndown>"#
    ));
    let mut nodes = sink.nodes.into_inner();
    let root = find_root(&nodes).ok_or(PasteError::NoPage)?;
    collapse_whitespace(&mut nodes, root);
    let markdown = Page::new(nodes, root)?.to_markdown()?;
    let markdown = trim_end(&markdown).trim_start_matches(['\t', '\r', '\n']);
    Ok(trim(markdown).to_owned())
}

fn find_root(nodes: &[Slot]) -> Option<usize> {
    let mut waiting = vec![DOCUMENT];
    while let Some(id) = waiting.pop() {
        let node = nodes.get(id)?;
        if attribute(node, "id") == Some("turndown-root") {
            return Some(id);
        }
        waiting.extend(node.children.iter().rev());
    }
    None
}

fn attribute<'a>(node: &'a Slot, name: &str) -> Option<&'a str> {
    let Kind::Element { attributes, .. } = &node.kind else {
        return None;
    };
    let found = attributes
        .iter()
        .find(|attribute| attribute.name.prefix.is_none() && *attribute.name.local == *name);
    found.map(|attribute| &*attribute.value)
}

/// The name of an HTML element. SVG and MathML have none here, for turndown tells them apart by case.
fn html_name(node: &Slot) -> &str {
    match &node.kind {
        Kind::Element { name, .. } if name.ns == ns!(html) => &name.local,
        _ => "",
    }
}

#[rustfmt::skip]
const BLOCKS: &[&str] = &[
    "address", "article", "aside", "audio", "blockquote", "body", "canvas", "center", "dd", "dir", "div", "dl",
    "dt", "fieldset", "figcaption", "figure", "footer", "form", "frameset", "h1", "h2", "h3", "h4", "h5", "h6",
    "header", "hgroup", "hr", "html", "isindex", "li", "main", "menu", "nav", "noframes", "noscript", "ol",
    "output", "p", "pre", "section", "table", "tbody", "td", "tfoot", "th", "thead", "tr", "ul",
];
const VOIDS: &[&str] = &[
    "area", "base", "br", "col", "command", "embed", "hr", "img", "input", "keygen", "link",
    "meta", "param", "source", "track", "wbr",
];
const MEANINGFUL_WHEN_BLANK: &[&str] = &[
    "a", "table", "thead", "tbody", "tfoot", "th", "td", "iframe", "script", "audio", "video",
];

/// Drops the spaces a browser would not show, the texts left empty by it, and comments. `<pre>` stays as it is.
fn collapse_whitespace(nodes: &mut [Slot], root: usize) {
    let mut previous_text: Option<usize> = None;
    let mut keeps_leading_space = false;
    // Each open element, and which of its children comes next.
    let mut open = vec![(root, 0)];
    while let Some((parent, index)) = open.last_mut() {
        let child = nodes
            .get(*parent)
            .and_then(|node| node.children.get(*index))
            .copied();
        let element = if let Some(child) = child {
            let ends_with_space = previous_text
                .and_then(|text| text_of(nodes, text))
                .is_none_or(|text| text.ends_with(' '));
            let is_kept = match nodes.get_mut(child).map(|node| &mut node.kind) {
                Some(Kind::Text(text)) => {
                    let mut collapsed = join_ascii_spaces(text);
                    if ends_with_space && !keeps_leading_space && collapsed.starts_with(' ') {
                        collapsed.remove(0);
                    }
                    *text = collapsed;
                    !text.is_empty()
                }
                Some(Kind::Element { .. }) => true,
                _ => false,
            };
            if !is_kept {
                if let Some(parent) = nodes.get_mut(*parent) {
                    parent.children.remove(*index);
                }
                continue;
            }
            *index += 1;
            if text_of(nodes, child).is_some() {
                previous_text = Some(child);
                continue;
            }
            if nodes
                .get(child)
                .is_some_and(|node| html_name(node) != "pre")
            {
                open.push((child, 0));
            }
            child
        } else {
            let parent = *parent;
            open.pop();
            if open.is_empty() {
                break;
            }
            parent
        };
        // An element counts when it opens and once more when it closes.
        let name = nodes.get(element).map(html_name).unwrap_or_default();
        if BLOCKS.contains(&name) || name == "br" {
            drop_trailing_space(nodes, previous_text.take());
            keeps_leading_space = false;
        } else if VOIDS.contains(&name) || name == "pre" {
            previous_text = None;
            keeps_leading_space = true;
        } else if previous_text.is_some() {
            keeps_leading_space = false;
        }
    }
    drop_trailing_space(nodes, previous_text);
    if let Some(last) = previous_text.filter(|&text| text_of(nodes, text) == Some("")) {
        let parent = nodes.get(last).and_then(|node| node.parent);
        if let Some(parent) = parent.and_then(|parent| nodes.get_mut(parent)) {
            parent.children.retain(|&child| child != last);
        }
    }
}

fn text_of(nodes: &[Slot], id: usize) -> Option<&str> {
    match nodes.get(id).map(|node| &node.kind) {
        Some(Kind::Text(text)) => Some(text),
        _ => None,
    }
}

fn drop_trailing_space(nodes: &mut [Slot], text: Option<usize>) {
    if let Some(Kind::Text(text)) = text
        .and_then(|text| nodes.get_mut(text))
        .map(|node| &mut node.kind)
        && text.ends_with(' ')
    {
        text.pop();
    }
}

const fn is_ascii_space(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\r' | '\n')
}

fn join_ascii_spaces(text: &str) -> String {
    let mut joined = String::with_capacity(text.len());
    for character in text.chars() {
        if !is_ascii_space(character) {
            joined.push(character);
        } else if !joined.ends_with(' ') {
            joined.push(' ');
        }
    }
    joined
}

/// What turndown asks about a node, worked out once for each.
#[derive(Clone, Copy, Default)]
struct Facts {
    parent: usize,
    index: usize,
    /// In a `<code>`, where text is not escaped.
    is_code: bool,
    /// Only spaces inside.
    is_blank_text: bool,
    /// The element or one inside it means something with nothing in it, like an image or a table cell.
    has_meaning: bool,
}

struct Page {
    nodes: Vec<Slot>,
    facts: Vec<Facts>,
    /// Every node inside the root, each before the ones inside it.
    order: Vec<usize>,
    root: usize,
}

static LANGUAGE: LazyLock<Regex> = LazyLock::new(|| pattern(r"language-(N+)"));
static HIGHLIGHT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"highlight-(?:text|source)-([a-z0-9]+)"));
static NEEDS_CODE_SPACE: LazyLock<Regex> = LazyLock::new(|| pattern(r"\A`|\A D*?[^ ]D* \z|`\z"));
static LINE_BREAKS: LazyLock<Regex> = LazyLock::new(|| pattern(r"\nS*"));
static ORDERED_MARKER: LazyLock<Regex> = LazyLock::new(|| pattern(r"\A([0-9]+)\. "));

impl Page {
    fn new(nodes: Vec<Slot>, root: usize) -> Result<Self, PasteError> {
        let mut facts = vec![Facts::default(); nodes.len()];
        let mut order = Vec::with_capacity(nodes.len());
        let mut waiting = vec![(root, 0)];
        while let Some((id, depth)) = waiting.pop() {
            if depth > MAX_DEPTH {
                return Err(PasteError::TooDeep);
            }
            if id != root {
                order.push(id);
            }
            let is_code = facts.get(id).is_some_and(|facts| facts.is_code);
            let children = nodes
                .get(id)
                .map(|node| node.children.as_slice())
                .unwrap_or_default();
            for (index, &child) in children.iter().enumerate().rev() {
                if let (Some(facts), Some(node)) = (facts.get_mut(child), nodes.get(child)) {
                    let name = html_name(node);
                    *facts = Facts {
                        parent: id,
                        index,
                        is_code: is_code || name == "code",
                        is_blank_text: !matches!(&node.kind, Kind::Text(text) if !text.chars().all(is_space)),
                        has_meaning: VOIDS.contains(&name) || MEANINGFUL_WHEN_BLANK.contains(&name),
                    };
                }
                waiting.push((child, depth + 1));
            }
        }
        for &id in order.iter().rev() {
            let Some(&inner) = facts.get(id) else {
                continue;
            };
            if let Some(outer) = facts.get_mut(inner.parent) {
                outer.is_blank_text &= inner.is_blank_text;
                outer.has_meaning |= inner.has_meaning;
            }
        }
        Ok(Self {
            nodes,
            facts,
            order,
            root,
        })
    }

    /// Children before their parents, so that nothing here recurses.
    fn to_markdown(&self) -> Result<String, PasteError> {
        let mut pieces: Vec<Option<String>> = vec![None; self.nodes.len()];
        for &id in self.order.iter().rev().chain([&self.root]) {
            let mut output = Output::default();
            for &child in self.children(id) {
                output.join(
                    &pieces
                        .get_mut(child)
                        .and_then(Option::take)
                        .unwrap_or_default(),
                );
            }
            let content = output.0.concat();
            let piece = match self.nodes.get(id).map(|node| &node.kind) {
                Some(Kind::Text(text)) if self.facts(id).is_code => text.clone(),
                Some(Kind::Text(text)) => escape_markdown(text),
                Some(Kind::Element { .. }) if id != self.root => self.element(id, content)?,
                _ => content,
            };
            if let Some(place) = pieces.get_mut(id) {
                *place = Some(piece);
            }
        }
        Ok(pieces
            .get_mut(self.root)
            .and_then(Option::take)
            .unwrap_or_default())
    }

    fn facts(&self, id: usize) -> Facts {
        self.facts.get(id).copied().unwrap_or_default()
    }

    fn children(&self, id: usize) -> &[usize] {
        self.nodes
            .get(id)
            .map(|node| node.children.as_slice())
            .unwrap_or_default()
    }

    fn html_name(&self, id: usize) -> &str {
        self.nodes.get(id).map(html_name).unwrap_or_default()
    }

    fn is_block(&self, id: usize) -> bool {
        BLOCKS.contains(&self.html_name(id))
    }

    fn is_element(&self, id: usize) -> bool {
        matches!(
            self.nodes.get(id).map(|node| &node.kind),
            Some(Kind::Element { .. })
        )
    }

    fn attribute(&self, id: usize, name: &str) -> &str {
        self.nodes
            .get(id)
            .and_then(|node| attribute(node, name))
            .unwrap_or_default()
    }

    /// The node `step` places after this one in its parent.
    fn sibling(&self, id: usize, step: isize) -> Option<usize> {
        let Facts { parent, index, .. } = self.facts(id);
        self.children(parent)
            .get(index.checked_add_signed(step)?)
            .copied()
    }

    fn text_content(&self, id: usize) -> String {
        let mut text = String::new();
        let mut waiting = vec![id];
        while let Some(id) = waiting.pop() {
            if let Some(piece) = text_of(&self.nodes, id) {
                text.push_str(piece);
            }
            waiting.extend(self.children(id).iter().rev());
        }
        text
    }

    fn element(&self, id: usize, content: String) -> Result<String, PasteError> {
        let (leading, trailing) = self.spaces_around(id);
        let content = if leading.is_empty() && trailing.is_empty() {
            content
        } else {
            trim(&content).to_owned()
        };
        Ok(format!(
            "{leading}{}{trailing}",
            self.replacement(id, content)?
        ))
    }

    /// The spaces at the edges of an inline element, which go outside its marks: `<b>a </b>` is `**a** `.
    fn spaces_around(&self, id: usize) -> (String, String) {
        if self.is_block(id) {
            return Default::default();
        }
        let text = self.text_content(id);
        let inner = text.trim_start_matches(is_space);
        let leading = &text[..text.len() - inner.len()];
        let trailing = &inner[inner.trim_end_matches(is_space).len()..];
        let leading_other = leading.trim_start_matches(is_ascii_space);
        let trailing_other = trailing.trim_end_matches(is_ascii_space);
        let is_flanked = |step: isize, touches: fn(&str) -> bool| {
            self.sibling(id, step).is_some_and(|sibling| {
                let has_text = text_of(&self.nodes, sibling).is_some()
                    || (self.is_element(sibling) && !self.is_block(sibling));
                has_text && touches(&self.text_content(sibling))
            })
        };
        let leading =
            if leading_other.len() < leading.len() && is_flanked(-1, |text| text.ends_with(' ')) {
                leading_other
            } else {
                leading
            };
        let trailing = if trailing_other.len() < trailing.len()
            && is_flanked(1, |text| text.starts_with(' '))
        {
            trailing_other
        } else {
            trailing
        };
        (leading.to_owned(), trailing.to_owned())
    }

    fn replacement(&self, id: usize, content: String) -> Result<String, PasteError> {
        let Some(Slot {
            kind: Kind::Element { name, .. },
            ..
        }) = self.nodes.get(id)
        else {
            return Ok(content);
        };
        let facts = self.facts(id);
        let html_name = self.html_name(id);
        let is_block = self.is_block(id);
        if facts.is_blank_text && !facts.has_meaning {
            return Ok(if is_block { "\n\n" } else { "" }.to_owned());
        }
        let parent = self.html_name(facts.parent);
        if parent == "li" && self.has_checkbox_type(id) {
            let is_checked = html_name == "input"
                && self
                    .nodes
                    .get(id)
                    .and_then(|node| attribute(node, "checked"))
                    .is_some();
            return Ok(if is_checked { "[x] " } else { "[ ] " }.to_owned());
        }
        let apart = |content: &str| format!("\n\n{content}\n\n");
        Ok(match name.local.to_lowercase().as_str() {
            "thead" | "tbody" | "tfoot" => content,
            "table" if html_name == "table" => {
                let first_row = self.first_row(id).ok_or(PasteError::TableWithNoRows)?;
                if self.is_heading_row(first_row) {
                    apart(&content.replacen("\n\n", "\n", 1))
                } else {
                    apart(&self.outer_html(id))
                }
            }
            "tr" => {
                let borders = self.heading_borders(id)?;
                let line = if borders.is_empty() { "" } else { "\n" };
                format!("\n{content}{line}{borders}")
            }
            "th" | "td" => self.cell(id, &content),
            "del" | "s" | "strike" => format!("~{content}~"),
            "div" => self.highlighted_code(id).unwrap_or_else(|| apart(&content)),
            "p" => apart(&content),
            "br" => "  \n".to_owned(),
            heading @ ("h1" | "h2" | "h3" | "h4" | "h5" | "h6") => {
                let level = usize::from(heading.as_bytes()[1] - b'0');
                apart(&format!("{} {content}", "#".repeat(level)))
            }
            "blockquote" => apart(&quote(content.trim_matches('\n'))),
            "ul" | "ol" => {
                let siblings = self.children(facts.parent);
                let last_element = siblings
                    .iter()
                    .rev()
                    .find(|&&sibling| self.is_element(sibling));
                if parent == "li" && last_element == Some(&id) {
                    format!("\n{content}")
                } else {
                    apart(&content)
                }
            }
            "li" => self.list_item(id, &content),
            "pre" if html_name == "pre" && self.first_child_is(id, "code") => self.fenced_code(id),
            "hr" => apart("* * *"),
            "a" if html_name == "a" && !self.attribute(id, "href").is_empty() => {
                let href = escape_link_destination(self.attribute(id, "href"));
                format!("[{content}]({href}{})", self.title_part(id))
            }
            "em" | "i" if trim(&content).is_empty() => String::new(),
            "em" | "i" => format!("_{content}_"),
            "strong" | "b" if trim(&content).is_empty() => String::new(),
            "strong" | "b" => format!("**{content}**"),
            "code"
                if html_name == "code"
                    && !(parent == "pre" && self.children(facts.parent).len() == 1) =>
            {
                inline_code(&content)
            }
            "img" => {
                let source = escape_link_destination(self.attribute(id, "src"));
                if source.is_empty() {
                    String::new()
                } else {
                    let alt = escape_markdown(&clean_attribute(self.attribute(id, "alt")));
                    format!("![{alt}]({source}{})", self.title_part(id))
                }
            }
            _ if is_block => apart(&content),
            _ => content,
        })
    }

    /// Kept from the original: it asks only for the `type` property, which a browser also gives other elements,
    /// so `<a type="checkbox">` in a list item turns into a box and its text goes.
    fn has_checkbox_type(&self, id: usize) -> bool {
        let value = self.attribute(id, "type");
        match self.html_name(id) {
            "input" => value.eq_ignore_ascii_case("checkbox"),
            "a" | "embed" | "link" | "object" | "ol" | "param" | "script" | "source" | "style"
            | "ul" => value == "checkbox",
            _ => false,
        }
    }

    fn first_child_is(&self, id: usize, name: &str) -> bool {
        self.children(id)
            .first()
            .is_some_and(|&first| self.html_name(first) == name)
    }

    fn title_part(&self, id: usize) -> String {
        let title = clean_attribute(self.attribute(id, "title")).replace('"', "\\\"");
        if title.is_empty() {
            title
        } else {
            format!(" \"{title}\"")
        }
    }

    fn list_item(&self, id: usize, content: &str) -> String {
        let Facts { parent, index, .. } = self.facts(id);
        let prefix = if self.html_name(parent) == "ol" {
            let siblings = self.children(parent).iter().take(index);
            let elements = siblings
                .filter(|&&sibling| self.is_element(sibling))
                .count();
            let index = f64::from(u32::try_from(elements).unwrap_or(u32::MAX));
            let position = match self.attribute(parent, "start") {
                "" => Some(index + 1.0),
                start => number(start).map(|start| start + index),
            };
            let position = position.map_or_else(
                || "NaN".to_owned(),
                |position| Number::new(position).to_string(),
            );
            format!("{position}.  ")
        } else {
            "*   ".to_owned()
        };
        let line_end = if content.ends_with('\n') { "\n" } else { "" };
        let content = format!("{}{line_end}", content.trim_matches('\n'));
        let content = content.replace('\n', &format!("\n{}", " ".repeat(prefix.len())));
        let next = if self.sibling(id, 1).is_some() {
            "\n"
        } else {
            ""
        };
        format!("{prefix}{content}{next}")
    }

    fn fenced_code(&self, pre: usize) -> String {
        let code = self.children(pre).first().copied().unwrap_or(pre);
        let language = LANGUAGE
            .captures(self.attribute(code, "class"))
            .map(|found| found[1].to_owned())
            .unwrap_or_default();
        let text = self.text_content(code);
        let longest = text
            .split(is_line_break)
            .map(|line| line.len() - line.trim_start_matches('`').len())
            .max()
            .unwrap_or_default();
        let fence = "`".repeat(if longest >= 3 { longest + 1 } else { 3 });
        let text = text.strip_suffix('\n').unwrap_or(&text);
        format!("\n\n{fence}{language}\n{text}\n{fence}\n\n")
    }

    /// `<div class="highlight-source-ts"><pre>`, as GitHub writes a code block.
    fn highlighted_code(&self, id: usize) -> Option<String> {
        if self.html_name(id) != "div" || !self.first_child_is(id, "pre") {
            return None;
        }
        let found = HIGHLIGHT.captures(self.attribute(id, "class"))?;
        let text = self.text_content(*self.children(id).first()?);
        Some(format!("\n\n```{}\n{text}\n```\n\n", &found[1]))
    }

    /// `table.rows[0]`: a row of the head, else of the body, else of the foot.
    fn first_row(&self, table: usize) -> Option<usize> {
        let row_in = |section: usize| {
            let mut rows = self.children(section).iter().copied();
            rows.find(|&row| self.html_name(row) == "tr")
        };
        let parts = self.children(table);
        let in_section = |name: &str| {
            let mut sections = parts.iter().filter(|&&part| self.html_name(part) == name);
            sections.find_map(|&section| row_in(section))
        };
        in_section("thead")
            .or_else(|| {
                parts.iter().find_map(|&part| match self.html_name(part) {
                    "tr" => Some(part),
                    "tbody" => row_in(part),
                    _ => None,
                })
            })
            .or_else(|| in_section("tfoot"))
    }

    fn is_heading_row(&self, row: usize) -> bool {
        let Facts { parent, index, .. } = self.facts(row);
        let is_first_body = || {
            self.html_name(parent) == "tbody"
                && self.sibling(parent, -1).is_none_or(|previous| {
                    self.html_name(previous) == "thead"
                        && self.text_content(previous).chars().all(is_space)
                })
        };
        match self.html_name(parent) {
            "thead" => true,
            section => {
                index == 0
                    && (section == "table" || is_first_body())
                    && self
                        .children(row)
                        .iter()
                        .all(|&cell| self.html_name(cell) == "th")
            }
        }
    }

    /// The `| --- |` line under a table's heading, or nothing for another row.
    fn heading_borders(&self, row: usize) -> Result<String, PasteError> {
        let mut borders = String::new();
        if self.is_heading_row(row) {
            for &cell in self.children(row) {
                if !self.is_element(cell) {
                    return Err(PasteError::TextBetweenHeadingCells);
                }
                let border = match self.attribute(cell, "align").to_lowercase().as_str() {
                    "left" => ":--",
                    "right" => "--:",
                    "center" => ":-:",
                    _ => "---",
                };
                borders.push_str(&self.cell(cell, border));
            }
        }
        Ok(borders)
    }

    fn cell(&self, id: usize, content: &str) -> String {
        let prefix = if self.facts(id).index == 0 { "| " } else { " " };
        format!("{prefix}{content} |")
    }

    /// A table with no heading row stays HTML, for markdown has none.
    fn outer_html(&self, id: usize) -> String {
        enum Step<'a> {
            Open(usize),
            Close(&'a str),
        }
        let mut html = String::new();
        let mut waiting = vec![Step::Open(id)];
        while let Some(step) = waiting.pop() {
            let id = match step {
                Step::Close(name) => {
                    html.push_str("</");
                    html.push_str(name);
                    html.push('>');
                    continue;
                }
                Step::Open(id) => id,
            };
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            match &node.kind {
                Kind::Document => {}
                Kind::Comment(text) => {
                    html.push_str("<!--");
                    html.push_str(text);
                    html.push_str("-->");
                }
                Kind::Text(text) => {
                    let parent = node
                        .parent
                        .map(|parent| self.html_name(parent))
                        .unwrap_or_default();
                    if RAW_TEXT.contains(&parent) {
                        html.push_str(text);
                    } else {
                        html.push_str(&escape_html(text));
                    }
                }
                Kind::Element {
                    name,
                    attributes,
                    contents,
                } => {
                    html.push('<');
                    html.push_str(&name.local);
                    for Attribute { name, value } in attributes {
                        html.push(' ');
                        if let Some(prefix) =
                            name.prefix.as_ref().filter(|prefix| !prefix.is_empty())
                        {
                            html.push_str(prefix);
                            html.push(':');
                        }
                        html.push_str(&name.local);
                        html.push_str("=\"");
                        html.push_str(&escape_html(value).replace('"', "&quot;"));
                        html.push('"');
                    }
                    html.push('>');
                    if NO_END_TAG.contains(&html_name(node)) {
                        continue;
                    }
                    waiting.push(Step::Close(&name.local));
                    let inside = contents.as_ref().map_or(id, |contents| contents.id);
                    waiting.extend(
                        self.children(inside)
                            .iter()
                            .rev()
                            .map(|&child| Step::Open(child)),
                    );
                }
            }
        }
        html
    }
}

const RAW_TEXT: &[&str] = &[
    "style",
    "script",
    "xmp",
    "iframe",
    "noembed",
    "noframes",
    "plaintext",
];
const NO_END_TAG: &[&str] = &[
    "area", "base", "basefont", "bgsound", "br", "col", "embed", "frame", "hr", "img", "input",
    "keygen", "link", "meta", "param", "source", "track", "wbr",
];

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('\u{a0}', "&nbsp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The markdown so far. Between two pieces go as many line breaks as the one with more of them has, two at
/// most, so only the last piece may be line breaks.
#[derive(Default)]
struct Output(Vec<String>);

impl Output {
    fn join(&mut self, piece: &str) {
        let mut last = self.0.pop().unwrap_or_default();
        let kept = last.trim_end_matches('\n').len();
        let added = piece.trim_start_matches('\n');
        let line_breaks = (last.len() - kept).max(piece.len() - added.len()).min(2);
        last.truncate(kept);
        let separator = "\n".repeat(line_breaks);
        self.0.extend(
            [last, separator, added.to_owned()]
                .into_iter()
                .filter(|piece| !piece.is_empty()),
        );
    }
}

fn escape_markdown(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    let hashes = text.len() - text.trim_start_matches('#').len();
    let is_marker = text.starts_with(['-', '=', '>'])
        || text.starts_with("+ ")
        || text.starts_with("~~~")
        || ((1..=6).contains(&hashes) && text[hashes..].starts_with(' '));
    if is_marker {
        escaped.push('\\');
    }
    for character in text.chars() {
        if matches!(character, '\\' | '*' | '`' | '[' | ']' | '_') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    ORDERED_MARKER.replace(&escaped, r"$1\. ").into_owned()
}

fn quote(content: &str) -> String {
    let mut quoted = "> ".to_owned();
    for character in content.chars() {
        quoted.push(character);
        if is_line_break(character) {
            quoted.push_str("> ");
        }
    }
    quoted
}

fn inline_code(content: &str) -> String {
    if content.is_empty() {
        return String::new();
    }
    let content = content.replace("\r\n", " ").replace(['\r', '\n'], " ");
    let space = if NEEDS_CODE_SPACE.is_match(&content) {
        " "
    } else {
        ""
    };
    let runs: Vec<usize> = content
        .split(|character| character != '`')
        .map(str::len)
        .collect();
    let mut fence = "`".to_owned();
    while runs.contains(&fence.len()) {
        fence.push('`');
    }
    format!("{fence}{space}{content}{space}{fence}")
}

fn clean_attribute(value: &str) -> String {
    LINE_BREAKS.replace_all(value, "\n").into_owned()
}

fn escape_link_destination(destination: &str) -> String {
    let mut escaped = String::with_capacity(destination.len());
    for character in destination.chars() {
        if matches!(character, '<' | '>' | '(' | ')') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    if escaped.contains(' ') {
        format!("<{escaped}>")
    } else {
        escaped
    }
}
