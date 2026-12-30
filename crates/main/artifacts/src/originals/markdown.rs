//! Markdown as HTML, the text `micromark` writes with its GitHub extension.
//!
//! `comrak` reads the Markdown, and the HTML is written here. HTML inside the Markdown is shown as text, and a
//! link to anything but the web or mail loses its address.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex};

use comrak::arena_tree::NodeEdge;
use comrak::nodes::{ListType, NodeCodeBlock, NodeLink, NodeList, NodeValue, TableAlignment};
use comrak::options::BrokenLinkReference;
use comrak::{Arena, Node, Options, ResolvedReference, parse_document};
use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::escape_html::escape_html;
use kangentic_shared_domain::js::encode_uri_component;
use regex::{Captures, Regex};

use crate::lock;

/// What a link may point at besides an address with no protocol.
const LINK_PROTOCOLS: &[&str] = &["http", "https", "irc", "ircs", "mailto", "xmpp"];
const PICTURE_PROTOCOLS: &[&str] = &["http", "https"];

/// `normalizeUri(url)`: escapes what a URL cannot hold, and leaves what is escaped already.
fn normalize_uri(url: &str) -> String {
    let mut normalized = String::with_capacity(url.len());
    let mut characters = url.char_indices();
    while let Some((index, character)) = characters.next() {
        let escaped = url.as_bytes().get(index + 1..index + 3);
        if character == '%'
            && escaped.is_some_and(|pair| pair.iter().all(u8::is_ascii_alphanumeric))
        {
            normalized.push_str(&url[index..index + 3]);
            characters.nth(1);
        } else if character.is_ascii_alphanumeric() || "!#$&'()*+,-./:;=?@_~".contains(character) {
            normalized.push(character);
        } else {
            normalized.push_str(&encode_uri_component(character.encode_utf8(&mut [0; 4])));
        }
    }
    normalized
}

/// `sanitizeUri(url, protocol)`: the URL for an attribute, or nothing when its protocol is not one of these.
fn sanitize_uri(url: &str, protocols: &[&str]) -> String {
    let value = escape_html(&normalize_uri(url));
    // A colon after one of the others is no protocol's.
    let first = value.find([':', '?', '#', '/']);
    let protocol = first
        .filter(|at| value[*at..].starts_with(':'))
        .map(|at| &value[..at]);
    match protocol {
        Some(protocol)
            if !protocols
                .iter()
                .any(|known| known.eq_ignore_ascii_case(protocol)) =>
        {
            String::new()
        }
        _ => value,
    }
}

/// `normalizeIdentifier(label)`, in lower case as an id is written.
fn footnote_id(label: &str) -> String {
    let words = label
        .split(['\t', '\n', '\r', ' '])
        .filter(|word| !word.is_empty());
    let label = words.collect::<Vec<_>>().join(" ");
    escape_html(&normalize_uri(
        &label.to_lowercase().to_uppercase().to_lowercase(),
    ))
}

const fn alignment(alignment: TableAlignment) -> &'static str {
    match alignment {
        TableAlignment::None => "",
        TableAlignment::Left => " align=\"left\"",
        TableAlignment::Right => " align=\"right\"",
        TableAlignment::Center => " align=\"center\"",
    }
}

/// Counts the brackets left open in the Markdown of a block, from its first line on. It goes on from where it stopped,
/// so that a paragraph of many links is read once.
#[derive(Default)]
struct BracketScan {
    /// The block's first line, from one.
    first: usize,
    /// Where it stopped, both from zero.
    line: usize,
    column: usize,
    open: usize,
}

impl BracketScan {
    /// How many are open before a place in the lines. An escaped one does not count.
    fn open_before(&mut self, source: &[&str], first: usize, line: usize, column: usize) -> usize {
        if self.first != first || (line, column) < (self.line, self.column) {
            *self = Self {
                first,
                line: first.saturating_sub(1),
                ..Self::default()
            };
        }
        while self.line <= line {
            let text = source
                .get(self.line)
                .map_or(&b""[..], |line| line.as_bytes());
            let end = if self.line == line {
                column.min(text.len())
            } else {
                text.len()
            };
            while self.column < end {
                let next = text[..end].get(self.column + 1);
                match text[self.column] {
                    b'\\' if matches!(next, Some(b'\\' | b'[' | b']')) => self.column += 1,
                    b'[' => self.open += 1,
                    b']' => self.open = self.open.saturating_sub(1),
                    _ => {}
                }
                self.column += 1;
            }
            if self.line == line {
                break;
            }
            self.line += 1;
            self.column = 0;
        }
        self.open
    }
}

#[derive(Default)]
struct Writer<'text> {
    /// The lines of the Markdown, for what the reader does not keep.
    source: Vec<&'text str>,
    /// The text being written. One is added for each part that is held back.
    buffers: Vec<String>,
    /// How many pictures are open. Their description is text with no tags.
    pictures: usize,
    /// Whether the list around the current item is tight, innermost last.
    tight: Vec<bool>,
    table: Vec<TableAlignment>,
    column: usize,
    in_header: bool,
    /// How often each footnote was called, in the order of their first calls.
    calls: IndexMap<String, usize>,
    footnotes: HashMap<String, String>,
    /// Whether the line ends of the text are left out, those inside a code block too.
    ///
    /// The original leaves them out from the end of a tight item's paragraph to the end of the item, so the
    /// lines of a code block there run together. Kept as it is.
    drops_line_ends: bool,
    /// Whether a tag was written last, and not text.
    after_tag: bool,
    /// Whether the last thing written is the end of a line of the text.
    after_line_end: bool,
    /// How much of the next text is written already.
    written: usize,
    /// How many brackets the texts of the block left open so far. They leave out the brackets in code.
    open_brackets: usize,
    /// The same for the Markdown, which shows the escaped ones.
    scan: BracketScan,
}

impl Writer<'_> {
    fn buffer(&mut self) -> &mut String {
        if self.buffers.is_empty() {
            self.buffers.push(String::new());
        }
        let last = self.buffers.len() - 1;
        &mut self.buffers[last]
    }

    fn raw(&mut self, text: &str) {
        self.after_tag = false;
        self.after_line_end = false;
        self.buffer().push_str(text);
    }

    fn text(&mut self, text: &str) {
        self.raw(&escape_html(text));
    }

    fn tag(&mut self, tag: &str) {
        if self.pictures == 0 {
            self.raw(tag);
            self.after_tag = true;
        }
    }

    fn hold(&mut self) {
        self.buffer();
        self.buffers.push(String::new());
    }

    fn release(&mut self) -> String {
        self.buffers.pop().unwrap_or_default()
    }

    /// Starts a new line, unless this is the start of one.
    fn new_line(&mut self) {
        let buffer = self.buffer();
        if !buffer.is_empty() && !buffer.ends_with('\n') {
            self.raw("\n");
        }
    }

    /// The end of the line a block ends on, written once for all the blocks that end there.
    fn line_end(&mut self, block: Node<'_>) {
        let is_last = block.next_sibling().is_none();
        let is_written_later = is_last
            && block
                .parent()
                .is_some_and(|parent| match &parent.data().value {
                    NodeValue::Item(_) | NodeValue::TaskItem(_) => parent.next_sibling().is_none(),
                    NodeValue::Document => false,
                    _ => true,
                });
        if !is_written_later && !self.drops_line_ends {
            self.raw("\n");
            self.after_line_end = true;
        }
    }

    /// The lines of a block that is shown as written.
    fn lines(&mut self, lines: &str) {
        if self.drops_line_ends {
            self.text(&lines.replace('\n', ""));
        } else {
            self.text(lines);
        }
    }

    fn open_block(&mut self, tag: &str) {
        self.new_line();
        self.tag(tag);
    }

    /// How many columns of a fence's indent the reader did not count, because it counts a tab as one.
    fn missed_indent(&self, node: Node<'_>, code: &NodeCodeBlock) -> usize {
        let line = self
            .source
            .get(node.data().sourcepos.start.line.saturating_sub(1))
            .copied()
            .unwrap_or_default();
        let blank = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
        if !code.fenced || !blank.contains('\t') {
            return 0;
        }
        let columns: usize = blank.bytes().fold(0, |column, byte| {
            if byte == b'\t' {
                column + 4 - column % 4
            } else {
                column + 1
            }
        });
        columns.saturating_sub(inset(node, line) + code.fence_offset)
    }

    fn code_block(&mut self, node: Node<'_>, code: &NodeCodeBlock) {
        let language = code.info.split([' ', '\t']).next().unwrap_or_default();
        self.open_block("<pre><code");
        if !language.is_empty() {
            self.tag(&format!(" class=\"language-{}\"", escape_html(language)));
        }
        self.tag(">");
        let missed = self.missed_indent(node, code);
        if missed > 0 {
            let lines = code.literal.split_inclusive('\n').map(|line| {
                let spaces = line
                    .bytes()
                    .take(missed)
                    .take_while(|byte| *byte == b' ')
                    .count();
                &line[spaces..]
            });
            self.lines(&lines.collect::<String>());
        } else {
            self.lines(&code.literal);
        }
        if !code.literal.trim_matches('\n').is_empty() {
            self.new_line();
        }
        self.tag("</code></pre>");
        if code.fenced && !code.closed {
            self.new_line();
        } else {
            self.line_end(node);
        }
    }

    fn list(&mut self, list: &NodeList) {
        self.tight.push(list.tight);
        match list.list_type {
            ListType::Bullet => self.open_block("<ul>\n"),
            ListType::Ordered if list.start == 1 => self.open_block("<ol>\n"),
            ListType::Ordered => self.open_block(&format!("<ol start=\"{}\">\n", list.start)),
        }
    }

    /// The Markdown a node starts with.
    fn source_at(&self, node: Node<'_>) -> &str {
        let start = node.data().sourcepos.start;
        start
            .line
            .checked_sub(1)
            .and_then(|line| self.source.get(line)?.get(start.column.checked_sub(1)?..))
            .unwrap_or_default()
    }

    /// Whether a bracket is open where a node starts.
    fn is_in_brackets(&mut self, node: Node<'_>) -> bool {
        if self.open_brackets == 0 {
            return false;
        }
        let start = node.data().sourcepos.start;
        let block = node.ancestors().find(|parent| parent.data().value.block());
        let first = block.map_or(start.line, |block| block.data().sourcepos.start.line);
        let (line, column) = (start.line.saturating_sub(1), start.column.saturating_sub(1));
        self.scan.open_before(&self.source, first, line, column) > 0
    }

    /// Follows the brackets into a node, once what it is has been decided.
    fn follow_brackets_into(&mut self, node: Node<'_>) {
        match &node.data().value {
            NodeValue::Text(text) => self.open_brackets = open_after(self.open_brackets, text),
            value if value.block() => self.open_brackets = 0,
            _ => {}
        }
    }

    /// Whether the reader made a link of plain text the original leaves alone: an address with a protocol but
    /// the web's, or a mail address right after a slash.
    fn is_plain_address(&mut self, node: Node<'_>, link: &NodeLink) -> bool {
        let follows_slash = || {
            node.previous_sibling().is_some_and(
                |before| matches!(&before.data().value, NodeValue::Text(text) if text.ends_with('/')),
            )
        };
        let is_other = link.url.split_once("://").is_some_and(|(protocol, host)| {
            let is_web = PICTURE_PROTOCOLS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(protocol));
            !is_web
                || !host
                    .trim_start_matches(['-', '_'])
                    .starts_with(char::is_alphanumeric)
        });
        let is_plain = !self.source_at(node).starts_with(['[', '<']);
        is_plain
            && (is_other
                || (link.url.starts_with("mailto:") && follows_slash())
                || self.is_in_brackets(node))
    }

    /// HTML in a line of text, with the spaces its later lines start with, which the reader drops.
    ///
    /// The original drops the first three columns of them itself. A tab it drops a part of leaves spaces.
    fn html_inline(&mut self, node: Node<'_>, html: &str) {
        let first = node.data().sourcepos.start.line;
        let mut lines = html.split('\n');
        self.text(lines.next().unwrap_or_default());
        for (index, line) in lines.enumerate() {
            let source = self.source.get(first + index).copied().unwrap_or_default();
            let lead = source.find(line.trim_start()).unwrap_or(0);
            self.raw("\n");
            let start = &source[..lead];
            self.raw(&blank_after(start, inset(node, start) + 3));
            self.text(line.trim_start_matches([' ', '\t']));
        }
    }

    fn task_item(&mut self, node: Node<'_>, symbol: Option<char>) {
        self.open_block("<li>");
        let mark = symbol.unwrap_or(' ');
        let Some(first) = node.first_child() else {
            // A mark with no text after it is text itself.
            self.text(&format!("[{mark}]"));
            return;
        };
        // Goes inside the paragraph, which a loose list has.
        if self.tight.last() == Some(&false) {
            self.open_block("<p>");
        }
        let checked = if symbol.is_some() {
            "checked=\"\" "
        } else {
            ""
        };
        self.tag(&format!(
            "<input type=\"checkbox\" disabled=\"\" {checked}/>"
        ));
        let starts_on_next_line = first
            .first_child()
            .is_some_and(|text| matches!(text.data().value, NodeValue::SoftBreak));
        if !starts_on_next_line {
            let after_mark = self
                .source_at(node)
                .split_once(&format!("[{mark}]"))
                .map_or("", |(_, after)| after);
            let space = if after_mark.starts_with('\t') {
                "\t"
            } else {
                " "
            };
            self.raw(space);
        }
        self.drops_line_ends = false;
    }

    fn title(link: &NodeLink) -> String {
        if link.title.is_empty() {
            String::new()
        } else {
            format!(" title=\"{}\"", escape_html(&link.title))
        }
    }

    fn footnote_call(&mut self, name: &str) {
        let id = footnote_id(name);
        let entry = self.calls.entry(id.clone());
        let number = entry.index() + 1;
        let count = entry.or_insert(0);
        *count += 1;
        let again = if *count > 1 {
            format!("-{count}")
        } else {
            String::new()
        };
        self.tag(&format!(
            "<sup><a href=\"#user-content-fn-{id}\" id=\"user-content-fnref-{id}{again}\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">{number}</a></sup>"
        ));
    }

    /// The footnotes that were called, after everything else.
    fn footnote_section(&mut self) {
        static LAST_PARAGRAPH: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"<\/p>\n?$", ""));
        if self.calls.is_empty() {
            return;
        }
        self.open_block(
            "<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>",
        );
        self.open_block("<ol>");
        for (index, (id, count)) in std::mem::take(&mut self.calls).into_iter().enumerate() {
            let number = index + 1;
            let references = (1..=count).map(|reference| {
                let (again, mark) = if reference > 1 {
                    (format!("-{reference}"), format!("<sup>{reference}</sup>"))
                } else {
                    (String::new(), String::new())
                };
                format!("<a href=\"#user-content-fnref-{id}{again}\" data-footnote-backref=\"\" aria-label=\"Back to reference {number}{again}\" class=\"data-footnote-backref\">\u{21A9}{mark}</a>")
            });
            let references = references.collect::<Vec<_>>().join(" ");
            let content = self.footnotes.remove(&id).unwrap_or_default();
            self.open_block(&format!("<li id=\"user-content-fn-{id}\">"));
            self.new_line();
            if LAST_PARAGRAPH.is_match(&content) {
                let content = LAST_PARAGRAPH.replace_all_with(&content, |found| {
                    format!(
                        " {references}{}",
                        found.get(0).map_or("", |end| end.as_str())
                    )
                });
                self.tag(&content);
            } else {
                self.tag(&content);
                self.new_line();
                self.tag(&references);
            }
            self.open_block("</li>");
        }
        self.open_block("</ol>");
        self.open_block("</section>");
    }

    /// Whether a link definition is on these lines, which no node covers. The reader takes definitions out, and
    /// covers every other line with text.
    fn has_definition(&self, lines: Range<usize>) -> bool {
        let first = lines.start.saturating_sub(1);
        let lines = self.source.iter().skip(first).take(lines.len());
        lines
            .map(|line| {
                line.trim_start_matches(|character: char| " \t>*+-.)0123456789".contains(character))
            })
            .any(|line| line.starts_with('['))
    }

    /// Whether a link definition is right before a block.
    fn follows_definition(&self, block: Node<'_>) -> bool {
        let before = block
            .previous_sibling()
            .map(|before| before.data().sourcepos.end.line + 1);
        let from = before.or_else(|| Some(block.parent()?.data().sourcepos.start.line));
        self.has_definition(from.unwrap_or(1)..block.data().sourcepos.start.line)
    }

    /// Whether a link definition is the last thing in a block.
    fn ends_in_definition(&self, block: Node<'_>) -> bool {
        let data = block.data();
        let from = match (block.last_child(), &data.value) {
            (Some(last), _) => last.data().sourcepos.end.line + 1,
            (
                None,
                NodeValue::Document
                | NodeValue::Item(_)
                | NodeValue::BlockQuote
                | NodeValue::FootnoteDefinition(_),
            ) => data.sourcepos.start.line,
            _ => return false,
        };
        self.has_definition(from..data.sourcepos.end.line + 1)
    }

    fn enter(&mut self, node: Node<'_>) {
        if node.data().value.block() && self.follows_definition(node) {
            self.drops_line_ends = true;
        }
        match &node.data().value {
            NodeValue::BlockQuote => {
                self.tight.push(false);
                self.open_block("<blockquote>\n");
            }
            NodeValue::List(list) => self.list(list),
            NodeValue::Item(_) => {
                self.open_block("<li>");
                self.after_tag = false;
            }
            NodeValue::TaskItem(item) => self.task_item(node, item.symbol),
            NodeValue::CodeBlock(code) => self.code_block(node, code),
            NodeValue::HtmlBlock(html) => {
                self.new_line();
                self.lines(html.literal.strip_suffix('\n').unwrap_or(&html.literal));
                self.line_end(node);
            }
            NodeValue::Paragraph => {
                self.drops_line_ends = false;
                if self.tight.last() != Some(&true) && !follows_task_mark(node) {
                    self.open_block("<p>");
                }
            }
            NodeValue::Heading(heading) => self.open_block(&format!("<h{}>", heading.level)),
            NodeValue::ThematicBreak => {
                self.open_block("<hr />");
                self.line_end(node);
            }
            NodeValue::FootnoteDefinition(_) => {
                self.tight.push(false);
                self.hold();
            }
            NodeValue::Table(table) => {
                self.table.clone_from(&table.alignments);
                self.open_block("<table>");
            }
            NodeValue::TableRow(is_header) => {
                self.column = 0;
                self.in_header = *is_header;
                if *is_header {
                    self.open_block("<thead>");
                } else if node.previous_sibling().is_some_and(is_header_row) {
                    self.tag("<tbody>");
                }
                self.open_block("<tr>");
            }
            NodeValue::TableCell => {
                let tag = if self.in_header { "th" } else { "td" };
                let align = self.table.get(self.column).copied().map_or("", alignment);
                self.open_block(&format!("<{tag}{align}>"));
            }
            NodeValue::Text(text) => {
                let written = std::mem::take(&mut self.written);
                self.text(text.get(written..).unwrap_or(text));
            }
            NodeValue::SoftBreak => self.raw("\n"),
            NodeValue::LineBreak => {
                self.tag("<br />");
                self.raw("\n");
            }
            NodeValue::Code(code) => {
                self.tag("<code>");
                self.text(&code.literal);
                self.tag("</code>");
            }
            NodeValue::HtmlInline(html) => self.html_inline(node, html),
            NodeValue::Emph => self.tag("<em>"),
            NodeValue::Strong => self.tag("<strong>"),
            NodeValue::Strikethrough => self.tag("<del>"),
            NodeValue::Link(link) if self.is_plain_address(node, link) => {}
            NodeValue::Link(link) => {
                let mut href = sanitize_uri(&link.url, LINK_PROTOCOLS);
                // A protocol typed before a mail address stays outside the link.
                if let Some(protocol) = ["mailto:", "xmpp:"]
                    .into_iter()
                    .find(|protocol| self.source_at(node).starts_with(protocol))
                {
                    self.text(protocol);
                    self.written = protocol.len();
                    href = sanitize_uri(
                        &format!("mailto:{}", link.url.trim_start_matches(protocol)),
                        LINK_PROTOCOLS,
                    );
                }
                self.tag(&format!("<a href=\"{href}\"{}>", Self::title(link)));
            }
            NodeValue::Image(_) => {
                self.pictures += 1;
                self.hold();
            }
            NodeValue::FootnoteReference(call) => self.footnote_call(&call.name),
            // The rest needs an extension that is off.
            _ => {}
        }
        self.follow_brackets_into(node);
    }

    fn leave(&mut self, node: Node<'_>) {
        if node.data().value.block() && self.ends_in_definition(node) {
            self.drops_line_ends = true;
        }
        match &node.data().value {
            NodeValue::BlockQuote => {
                self.tight.pop();
                self.open_block("</blockquote>");
                self.drops_line_ends = false;
                self.line_end(node);
            }
            NodeValue::List(list) => {
                self.tight.pop();
                self.open_block(match list.list_type {
                    ListType::Bullet => "</ul>",
                    ListType::Ordered => "</ol>",
                });
                self.line_end(node);
            }
            NodeValue::Item(_) | NodeValue::TaskItem(_) => {
                if self.after_tag && !self.drops_line_ends {
                    self.new_line();
                }
                self.tag("</li>");
                self.drops_line_ends = false;
            }
            NodeValue::Paragraph => {
                if self.tight.last() == Some(&true) {
                    self.drops_line_ends = true;
                } else {
                    self.tag("</p>");
                }
                self.line_end(node);
            }
            NodeValue::Heading(heading) => {
                self.tag(&format!("</h{}>", heading.level));
                if heading.setext {
                    self.drops_line_ends = false;
                }
                self.line_end(node);
            }
            NodeValue::FootnoteDefinition(definition) => {
                self.tight.pop();
                let content = self.release();
                self.footnotes
                    .entry(footnote_id(&definition.name))
                    .or_insert(content);
                self.after_tag = false;
            }
            NodeValue::Table(_) => {
                if node.last_child().is_some_and(|row| !is_header_row(row)) {
                    self.open_block("</tbody>");
                }
                self.drops_line_ends = false;
                self.open_block("</table>");
                self.line_end(node);
            }
            NodeValue::TableRow(is_header) => {
                self.open_block("</tr>");
                if *is_header {
                    self.open_block("</thead>");
                    if node.next_sibling().is_some() && !self.drops_line_ends {
                        self.raw("\n");
                    }
                }
            }
            NodeValue::TableCell => {
                self.column += 1;
                self.tag(if self.in_header { "</th>" } else { "</td>" });
            }
            NodeValue::Emph => self.tag("</em>"),
            NodeValue::Strong => self.tag("</strong>"),
            NodeValue::Strikethrough => self.tag("</del>"),
            NodeValue::Link(link) if self.is_plain_address(node, link) => {}
            NodeValue::Link(_) => self.tag("</a>"),
            NodeValue::Image(link) => {
                self.pictures = self.pictures.saturating_sub(1);
                let label = self.release();
                let source = sanitize_uri(&link.url, PICTURE_PROTOCOLS);
                self.tag(&format!("<img src=\"{source}\" alt=\""));
                self.raw(&label);
                self.tag(&format!("\"{} />", Self::title(link)));
            }
            _ => {}
        }
    }
}

/// How many columns the lists, quotes and notes around a node take from a line that begins with `start`.
///
/// A line may leave out the mark of its quote. Then that quote takes nothing, and neither does what is in it.
fn inset(node: Node<'_>, start: &str) -> usize {
    let mut marks = start.matches('>').count();
    let mut columns = 0;
    let parents: Vec<_> = node.ancestors().skip(1).collect();
    for parent in parents.into_iter().rev() {
        columns += match &parent.data().value {
            NodeValue::Item(item) => item.marker_offset + item.padding,
            NodeValue::TaskItem(_) => parent.parent().map_or(0, |list| match &list.data().value {
                NodeValue::List(list) => list.marker_offset + list.padding,
                _ => 0,
            }),
            NodeValue::BlockQuote if marks == 0 => break,
            NodeValue::BlockQuote => {
                marks -= 1;
                2
            }
            NodeValue::FootnoteDefinition(_) => 4,
            _ => 0,
        };
    }
    columns
}

/// The spaces and tabs at the end of a text, but for those in its first columns.
fn blank_after(text: &str, columns: usize) -> String {
    let blank = text.trim_end_matches([' ', '\t']).len();
    let mut column = 0;
    let mut kept = String::new();
    for (index, byte) in text.bytes().enumerate() {
        let start = column;
        column += if byte == b'\t' { 4 - column % 4 } else { 1 };
        if index < blank || column <= columns {
            continue;
        }
        if start >= columns {
            kept.push(char::from(byte));
        } else {
            kept.extend(std::iter::repeat_n(' ', column - columns));
        }
    }
    kept
}

/// How many brackets are open after a text, of those open before it and those in it.
fn open_after(open: usize, text: &str) -> usize {
    text.bytes().fold(open, |open, byte| match byte {
        b'[' => open + 1,
        b']' => open.saturating_sub(1),
        _ => open,
    })
}

fn is_header_row(row: Node<'_>) -> bool {
    matches!(row.data().value, NodeValue::TableRow(true))
}

/// Whether the paragraph is the one a task's mark is in.
fn follows_task_mark(paragraph: Node<'_>) -> bool {
    paragraph.previous_sibling().is_none()
        && paragraph
            .parent()
            .is_some_and(|parent| matches!(parent.data().value, NodeValue::TaskItem(_)))
}

fn options() -> Options<'static> {
    let mut options = Options::default();
    options.extension.autolink = true;
    options.extension.footnotes = true;
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.tasklist = true;
    options.parse.leave_footnote_definitions = true;
    // Without it, a host with no dot, such as `localhost`, is no link.
    options.parse.relaxed_autolinks = true;
    options
}

/// What a label points at, or `None` when nothing in the text defines it.
type References = HashMap<String, Option<ResolvedReference>>;

/// Reads the Markdown.
///
/// `comrak` stops looking up references once the addresses it gave are longer than the text, or than 100,000 bytes.
/// The original has no such limit, so the labels past it are looked up apart.
fn document_of<'arena>(arena: &'arena Arena<'arena>, text: &str) -> Node<'arena> {
    if !text.contains("]:") {
        return parse_document(arena, text, &options());
    }
    let mut known = References::new();
    loop {
        let asked = Mutex::new(IndexSet::new());
        let look_up = |label: BrokenLinkReference<'_>| {
            let answer = known.get(label.normalized);
            if answer.is_none() {
                lock(&asked).insert(label.normalized.to_owned());
            }
            answer.cloned().flatten()
        };
        let mut options = options();
        options.parse.broken_link_callback = Some(Arc::new(look_up));
        let document = parse_document(arena, text, &options);
        drop(options);
        let asked = std::mem::take(&mut *lock(&asked));
        if asked.is_empty() {
            return document;
        }
        look_up_apart(text, asked, &mut known);
    }
}

/// Looks up labels with each in a paragraph of its own before the text. One read finds as many as the limit allows.
fn look_up_apart(text: &str, labels: IndexSet<String>, known: &mut References) {
    let mut waiting: Vec<String> = labels.into_iter().collect();
    while !waiting.is_empty() {
        let mut probe: String = waiting
            .iter()
            .map(|label| format!("[{label}]\n\n"))
            .collect();
        probe.push_str(text);
        let arena = Arena::new();
        let document = parse_document(&arena, &probe, &options());
        let count = waiting.len();
        let mut unfound = Vec::new();
        for (label, paragraph) in waiting.into_iter().zip(document.children()) {
            match paragraph
                .first_child()
                .map(|link| link.data().value.clone())
            {
                Some(NodeValue::Link(link)) => {
                    let NodeLink { url, title } = *link;
                    known.insert(label, Some(ResolvedReference { url, title }));
                }
                _ => unfound.push(label),
            }
        }
        if unfound.len() == count {
            known.extend(unfound.into_iter().map(|label| (label, None)));
            return;
        }
        waiting = unfound;
    }
}

/// Takes the data of pictures written into the text out of it, since one alone can be longer than the limit on
/// references. Each has a word in its place, to be put back in the HTML.
fn without_picture_data(text: &str) -> (String, Vec<(String, String)>) {
    static DATA: LazyLock<Regex> = LazyLock::new(|| {
        #[expect(
            clippy::expect_used,
            reason = "the pattern is a constant, and the tests use it"
        )]
        Regex::new(r"(?i)(data:[a-z]+/[a-z0-9.+-]+;base64,)([a-z0-9+/]{1000,})")
            .expect("a pattern in the source is valid")
    });
    let mut word = "PictureData".to_owned();
    while text.contains(&word) {
        word.push('X');
    }
    let mut taken = Vec::new();
    let text = DATA.replace_all(text, |found: &Captures<'_>| {
        let place = format!("{word}{}E", taken.len());
        let short = format!("{}{place}", &found[1]);
        taken.push((place, found[2].to_owned()));
        short
    });
    (text.into_owned(), taken)
}

/// `micromark(text, { extensions: [gfm()], htmlExtensions: [gfmHtml()] })`
#[must_use]
pub fn markdown_html(text: &str) -> String {
    let arena = Arena::new();
    let line_end = match text.find(['\n', '\r']) {
        Some(at) if text[at..].starts_with("\r\n") => "\r\n",
        Some(at) if text[at..].starts_with('\r') => "\r",
        _ => "\n",
    };
    let text = text
        .replace('\0', "\u{FFFD}")
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let (text, picture_data) = without_picture_data(&text);
    let document = document_of(&arena, &text);
    let mut writer = Writer {
        source: text.split('\n').collect(),
        ..Writer::default()
    };
    for edge in document.traverse() {
        match edge {
            NodeEdge::Start(node) => writer.enter(node),
            NodeEdge::End(node) => writer.leave(node),
        }
    }
    // A last line with no end in the text has none in the HTML either.
    let ends_open = !text.trim_end_matches([' ', '\t']).ends_with('\n');
    let ends_in_definition = writer.ends_in_definition(document)
        || document
            .last_child()
            .is_some_and(|last| matches!(last.data().value, NodeValue::FootnoteDefinition(_)));
    if ends_open && !ends_in_definition && writer.after_line_end {
        writer.buffer().pop();
    }
    writer.footnote_section();
    let mut html = std::mem::take(writer.buffer());
    for (place, data) in picture_data {
        if html.contains(&place) {
            html = html.replace(&place, &data);
        }
    }
    // The lines end as the text's first one does.
    if line_end == "\n" {
        html
    } else {
        html.replace('\n', line_end)
    }
}
