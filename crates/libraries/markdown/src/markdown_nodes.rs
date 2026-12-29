//! Markdown as the tree it is drawn from: what `remark-parse`, `remark-gfm` and `remark-rehype` make of it.
//!
//! `comrak` reads the text. The order of properties, the line breaks between blocks and the names of the
//! footnotes are those of `mdast-util-to-hast`.

use std::collections::HashMap;
use std::fmt::Write;

use comrak::nodes::{
    AstNode, LineColumn, ListType, NodeCodeBlock, NodeLink, NodeList, NodeTaskItem, NodeValue,
    TableAlignment,
};
use comrak::{Arena, Options, parse_document};

use crate::markdown_autolinks::{Piece, link_addresses, still_open};
use crate::markdown_document_pipeline::{Element, ListItem, Node, Properties, PropertyValue};
use crate::markdown_marks::Marked;
use crate::markdown_ticks::unclosed_ticks;

/// How deep the text is read. What lies deeper is one text. A page draws fewer levels than this, and a list has
/// two elements for each, so a document stays below the 500 elements at which `document_nodes` gives up. The
/// original draws an error near 2,000.
const MAX_DEPTH: usize = 200;

/// The nodes to draw for `markdown`. HTML in it is a [`Node::Raw`]. `id_prefix` goes in front of the ids of
/// footnotes.
#[must_use]
pub fn markdown_nodes(markdown: &str, id_prefix: &str) -> Vec<Node> {
    let arena = Arena::new();
    let markdown = markdown.replace('\0', "\u{fffd}");
    let mut marked = Marked::new(&markdown);
    let mut root = parse_document(&arena, &marked.text, &options());
    let ticks = unclosed_ticks(root, &marked.text, &lines(&marked.text));
    if !ticks.is_empty() {
        marked.escape_ticks(&ticks);
        root = parse_document(&arena, &marked.text, &options());
    }
    let mut reader = Reader {
        id_prefix,
        definitions: HashMap::new(),
        order: Vec::new(),
        counts: HashMap::new(),
        depth: 0,
        lines: lines(&marked.text),
        marked: &marked,
        open_brackets: 0,
        is_in_link: false,
    };
    for node in root.descendants() {
        if let NodeValue::FootnoteDefinition(definition) = &node.data().value {
            let id = footnote_id(&definition.name);
            reader.definitions.entry(id).or_insert(node);
        }
    }
    let mut nodes = wrap(reader.all(root), false);
    if let Some(footer) = reader.footer() {
        nodes.push(Node::text("\n"));
        nodes.push(footer);
    }
    marked.clean_all(&mut nodes);
    nodes
}

fn options() -> Options<'static> {
    let mut options = Options::default();
    options.extension.autolink = true;
    options.extension.footnotes = true;
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.tasklist = true;
    options.parse.leave_footnote_definitions = true;
    options
}

/// The text before an address, its address and shown text, and the text after it.
type AddressInText = (String, Option<(String, String)>, String);

struct Reader<'nodes> {
    id_prefix: &'nodes str,
    definitions: HashMap<String, &'nodes AstNode<'nodes>>,
    /// The footnotes that are referred to, the first one first.
    order: Vec<String>,
    /// How often each is.
    counts: HashMap<String, usize>,
    depth: usize,
    /// The lines of the text, each with what ends it.
    lines: Vec<&'nodes str>,
    marked: &'nodes Marked<'nodes>,
    /// How many are open in the paragraph, heading or cell, up to here.
    open_brackets: usize,
    is_in_link: bool,
}

impl<'nodes> Reader<'nodes> {
    /// The nodes of every child: `state.all`.
    fn all(&mut self, parent: &'nodes AstNode<'nodes>) -> Vec<Node> {
        if self.depth >= MAX_DEPTH {
            return vec![Node::text(plain_text(parent))];
        }
        self.depth += 1;
        if matches!(
            parent.data().value,
            NodeValue::Paragraph | NodeValue::Heading(_) | NodeValue::TableCell
        ) {
            self.open_brackets = 0;
        }
        let mut nodes = Vec::new();
        // comrak has a node for each line and each piece of a text, and remark one for all of them.
        let mut text = String::new();
        let mut follows_break = false;
        for child in parent.children() {
            match &child.data().value {
                NodeValue::Text(more) => {
                    text.push_str(more);
                    continue;
                }
                NodeValue::SoftBreak => {
                    text.push_str(self.line_end(child));
                    continue;
                }
                NodeValue::Link(link) => {
                    if let Some((before, linked, after)) = self.address_in_text(child, link, &text)
                    {
                        text.push_str(&before);
                        if let Some((url, shown)) = linked {
                            self.push_text(&mut nodes, &mut text, &mut follows_break);
                            nodes.push(link_to(&url, shown));
                            follows_break = false;
                        }
                        text.push_str(&after);
                        continue;
                    }
                }
                _ => {}
            }
            self.push_text(&mut nodes, &mut text, &mut follows_break);
            let is_break = matches!(child.data().value, NodeValue::LineBreak);
            let mut drawn = self.one(child);
            if follows_break && let Some(Node::Element(element)) = drawn.first_mut() {
                trim_first_text(element);
            }
            nodes.append(&mut drawn);
            follows_break = is_break;
        }
        self.push_text(&mut nodes, &mut text, &mut follows_break);
        self.depth -= 1;
        nodes
    }

    /// The text up to here as nodes, without the spaces around its line breaks.
    fn push_text(&mut self, nodes: &mut Vec<Node>, text: &mut String, follows_break: &mut bool) {
        if text.is_empty() {
            return;
        }
        let mut text = std::mem::take(text);
        self.marked.clean(&mut text);
        let open_brackets = self.open_brackets;
        self.open_brackets = still_open(open_brackets, &text);
        let pieces = if self.is_in_link {
            vec![Piece::Text(text)]
        } else {
            link_addresses(&text, open_brackets)
        };
        for piece in pieces {
            let follows_break = std::mem::take(follows_break);
            nodes.push(match piece {
                Piece::Text(text) if follows_break => {
                    Node::text(trim_lines(&text).trim_start_matches([' ', '\t']))
                }
                Piece::Text(text) => Node::text(trim_lines(&text)),
                Piece::Link { url, shown } => link_to(&url, shown),
            });
        }
    }

    /// What ends the line that `line_break` stands on.
    fn line_end(&self, line_break: &AstNode<'nodes>) -> &'nodes str {
        let line = line_break.data().sourcepos.start.line;
        let line = self
            .lines
            .get(line.saturating_sub(1))
            .copied()
            .unwrap_or_default();
        let end = &line[line.trim_end_matches(['\r', '\n']).len()..];
        if end.is_empty() { "\n" } else { end }
    }

    /// An address in the text that comrak links and remark does not, or not all of it: the text before it, its
    /// address and shown text, and the text after it. `ftp:` is text, after `mailto:` and `xmpp:` only the mail
    /// address is a link, and a bracket at the end is not part of it.
    fn address_in_text(
        &self,
        node: &'nodes AstNode<'nodes>,
        link: &NodeLink,
        text_before: &str,
    ) -> Option<AddressInText> {
        let start = node.data().sourcepos.start;
        let line = self.lines.get(start.line.checked_sub(1)?)?;
        if matches!(
            line.as_bytes().get(start.column.checked_sub(1)?),
            Some(b'<' | b'[')
        ) {
            return None;
        }
        let shown = plain_text(node);
        let prefix = link.url.strip_suffix(shown.as_str())?;
        if shown
            .get(..4)
            .is_some_and(|protocol| protocol.eq_ignore_ascii_case("ftp:"))
        {
            return Some((shown, None, String::new()));
        }
        let mail = shown.split_once(':').filter(|(protocol, _)| {
            prefix.is_empty()
                && ["mailto", "xmpp"]
                    .iter()
                    .any(|known| protocol.ends_with(known))
        });
        if let Some((protocol, address)) = mail {
            // comrak counts a bracket that closes none against this one, and the reader of the original links nothing in it.
            if still_open(self.open_brackets, text_before) > 0 {
                return Some((shown, None, String::new()));
            }
            let (email, after) = address.split_at(address.find('/').unwrap_or(address.len()));
            let linked = (format!("mailto:{email}"), email.to_owned());
            return Some((format!("{protocol}:"), Some(linked), after.to_owned()));
        }
        // Where the brackets of a link or picture around it end, so does the address.
        let ends = ["](", "]["].iter().filter_map(|end| shown.find(end));
        let end = ends.min().unwrap_or(shown.len());
        let (address, after) = shown.split_at(without_trail(&shown[..end]).len());
        Some((
            String::new(),
            Some((format!("{prefix}{address}"), address.to_owned())),
            after.to_owned(),
        ))
    }

    /// `state.one`
    fn one(&mut self, node: &'nodes AstNode<'nodes>) -> Vec<Node> {
        let drawn = match &node.data().value {
            NodeValue::BlockQuote => element("blockquote", wrap(self.all(node), true)),
            NodeValue::Code(code) => element(
                "code",
                vec![Node::text(code.literal.replace(['\r', '\n'], " "))],
            ),
            NodeValue::CodeBlock(code) => code_block(code),
            NodeValue::Emph => element("em", self.all(node)),
            NodeValue::FootnoteReference(reference) => self.footnote_reference(&reference.name),
            NodeValue::Heading(heading) => element(heading_tag(heading.level), self.all(node)),
            NodeValue::HtmlBlock(html) => raw(without_line_end(&html.literal)),
            NodeValue::HtmlInline(html) => raw(html),
            NodeValue::Image(image) => picture(image, plain_text(node)),
            NodeValue::LineBreak => return vec![element("br", Vec::new()), Node::text("\n")],
            NodeValue::Link(link) => {
                self.is_in_link = true;
                let children = self.all(node);
                self.is_in_link = false;
                element_with("a", address("href", link), children)
            }
            NodeValue::List(list) => self.list(node, list),
            NodeValue::Paragraph => element("p", self.all(node)),
            NodeValue::Strikethrough => element("del", self.all(node)),
            NodeValue::Strong => element("strong", self.all(node)),
            NodeValue::Table(table) => self.table(node, &table.alignments),
            NodeValue::ThematicBreak => element("hr", Vec::new()),
            // A footnote's text stands at the end. The others only an extension that is off makes.
            _ => return Vec::new(),
        };
        vec![drawn]
    }

    fn list(&mut self, node: &'nodes AstNode<'nodes>, list: &NodeList) -> Node {
        let mut items = Vec::new();
        let mut has_task = false;
        for item in node.children() {
            let mut parts = self.all(item);
            let mut checked = None;
            if let NodeValue::TaskItem(task) = &item.data().value
                && let Some(Node::Element(first)) = task_paragraph(&mut parts, item, task)
            {
                let shown = format!("[{}]", task.symbol.unwrap_or(' '));
                // Nothing after the brackets, or something right behind them: they are none of a box.
                let is_text =
                    first.children.is_empty() || self.goes_on(task.symbol_sourcepos.start);
                match first.children.first_mut() {
                    Some(Node::Text { value }) if is_text => value.insert_str(0, &shown),
                    _ if is_text => first.children.insert(0, Node::text(shown)),
                    // The line break after a box is not part of the text, but for half of a `\r\n`.
                    Some(Node::Text { value }) if value.starts_with(['\r', '\n']) => {
                        value.remove(0);
                        if value.is_empty() {
                            first.children.remove(0);
                        }
                    }
                    _ => {}
                }
                checked = (!is_text).then_some(task.symbol.is_some());
            }
            has_task |= checked.is_some();
            items.push(list_item(parts, checked, !list.tight));
        }
        let is_ordered = list.list_type == ListType::Ordered;
        let mut properties = Properties::new();
        if is_ordered && list.start != 1 {
            properties.insert("start".to_owned(), number(list.start));
        }
        if has_task {
            properties.insert("className".to_owned(), names(&["contains-task-list"]));
        }
        let tag_name = if is_ordered { "ol" } else { "ul" };
        element_with(tag_name, properties, wrap(items, true))
    }

    /// Whether something other than a space follows the brackets around the mark at `place`.
    fn goes_on(&self, place: LineColumn) -> bool {
        let line = place.line.checked_sub(1);
        let line = line.and_then(|line| self.lines.get(line));
        let after = line.and_then(|line| line.as_bytes().get(place.column + 1));
        after.is_some_and(|after| !b" \t\r\n".contains(after))
    }

    fn table(&mut self, node: &'nodes AstNode<'nodes>, alignments: &[TableAlignment]) -> Node {
        let mut rows = Vec::new();
        for (index, row) in node.children().enumerate() {
            let tag_name = if index == 0 { "th" } else { "td" };
            let mut cells = row.children();
            let mut drawn = Vec::new();
            for alignment in alignments {
                let mut properties = Properties::new();
                let side = match alignment {
                    TableAlignment::None => None,
                    TableAlignment::Left => Some("left"),
                    TableAlignment::Center => Some("center"),
                    TableAlignment::Right => Some("right"),
                };
                if let Some(side) = side {
                    properties.insert("align".to_owned(), side.into());
                }
                let children = cells.next().map(|cell| self.all(cell));
                drawn.push(element_with(
                    tag_name,
                    properties,
                    children.unwrap_or_default(),
                ));
            }
            rows.push(element("tr", wrap(drawn, true)));
        }
        let mut parts = Vec::new();
        let body = rows.split_off(rows.len().min(1));
        if !rows.is_empty() {
            parts.push(element("thead", wrap(rows, true)));
        }
        if !body.is_empty() {
            parts.push(element("tbody", wrap(body, true)));
        }
        element("table", wrap(parts, true))
    }

    fn footnote_reference(&mut self, name: &str) -> Node {
        let id = footnote_id(name);
        let count = self.counts.entry(id.clone()).or_default();
        *count += 1;
        let again = again_suffix(*count);
        if *count == 1 {
            self.order.push(id.clone());
        }
        let place = self.order.iter().position(|known| *known == id);
        let shown = place.map_or(0, |place| place + 1).to_string();
        let (prefix, id) = (self.id_prefix, normalize_uri(&id));
        let properties = Properties::from_iter([
            ("href".to_owned(), text(format!("#{prefix}fn-{id}"))),
            ("id".to_owned(), text(format!("{prefix}fnref-{id}{again}"))),
            ("dataFootnoteRef".to_owned(), PropertyValue::Flag(true)),
            ("ariaDescribedBy".to_owned(), names(&["footnote-label"])),
        ]);
        element(
            "sup",
            vec![element_with("a", properties, vec![Node::text(shown)])],
        )
    }

    /// The footnotes at the end: `footer.js`.
    fn footer(&mut self) -> Option<Node> {
        let mut contents = Vec::new();
        // A footnote can refer to one more.
        while let Some(id) = self.order.get(contents.len()).cloned() {
            // comrak names none that has no definition.
            let definition = self.definitions.get(&id).copied();
            let content = definition.map(|definition| self.all(definition));
            contents.push((id, content.unwrap_or_default()));
        }
        let mut items = Vec::new();
        for (index, (id, mut content)) in contents.into_iter().enumerate() {
            let count = self.counts.get(&id).copied().unwrap_or_default();
            let id = normalize_uri(&id);
            let mut back = self.back_references(index, count, &id);
            match content.last_mut() {
                Some(Node::Element(tail)) if tail.tag_name == "p" => {
                    if let Some(Node::Text { value }) = tail.children.last_mut() {
                        value.push(' ');
                    } else {
                        tail.children.push(Node::text(" "));
                    }
                    tail.children.append(&mut back);
                }
                _ => content.append(&mut back),
            }
            let id = text(format!("{}fn-{id}", self.id_prefix));
            let properties = Properties::from_iter([("id".to_owned(), id)]);
            items.push(element_with("li", properties, wrap(content, true)));
        }
        if items.is_empty() {
            return None;
        }
        let label = Properties::from_iter([
            ("className".to_owned(), names(&["sr-only"])),
            ("id".to_owned(), "footnote-label".into()),
        ]);
        let section = Properties::from_iter([
            ("dataFootnotes".to_owned(), PropertyValue::Flag(true)),
            ("className".to_owned(), names(&["footnotes"])),
        ]);
        let children = vec![
            element_with("h2", label, vec![Node::text("Footnotes")]),
            Node::text("\n"),
            element("ol", wrap(items, true)),
            Node::text("\n"),
        ];
        Some(element_with("section", section, children))
    }

    /// The arrows from a footnote to each place that refers to it.
    fn back_references(&self, index: usize, count: usize, id: &str) -> Vec<Node> {
        let mut nodes = Vec::new();
        for time in 1..=count {
            if time > 1 {
                nodes.push(Node::text(" "));
            }
            let again = again_suffix(time);
            let href = format!("#{}fnref-{id}{again}", self.id_prefix);
            let label = format!("Back to reference {}{again}", index + 1);
            let properties = Properties::from_iter([
                ("href".to_owned(), text(href)),
                ("dataFootnoteBackref".to_owned(), "".into()),
                ("ariaLabel".to_owned(), text(label)),
                ("className".to_owned(), names(&["data-footnote-backref"])),
            ]);
            let mut children = vec![Node::text("\u{21a9}")];
            if time > 1 {
                children.push(element("sup", vec![Node::text(time.to_string())]));
            }
            nodes.push(element_with("a", properties, children));
        }
        nodes
    }
}

/// What a second and later mention of a footnote has after its name.
fn again_suffix(count: usize) -> String {
    if count > 1 {
        format!("-{count}")
    } else {
        String::new()
    }
}

/// The first text in an element that stands after a line break.
fn trim_first_text(element: &mut Element) {
    if let Some(Node::Text { value }) = element.children.first_mut() {
        *value = value.trim_start_matches([' ', '\t']).to_owned();
    }
}

/// The lines of a text, each with the line break that ends it.
fn lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some(index) = rest.find(['\r', '\n']) {
        let length = if rest[index..].starts_with("\r\n") {
            2
        } else {
            1
        };
        let (line, after) = rest.split_at(index + length);
        lines.push(line);
        rest = after;
    }
    lines.push(rest);
    lines
}

/// `trim-lines`: no spaces or tabs around a line break.
fn trim_lines(text: &str) -> String {
    let mut trimmed = String::with_capacity(text.len());
    for (index, line) in lines(text).into_iter().enumerate() {
        let (mut content, end) = line.split_at(line.trim_end_matches(['\r', '\n']).len());
        if index > 0 {
            content = content.trim_start_matches([' ', '\t']);
        }
        if !end.is_empty() {
            content = content.trim_end_matches([' ', '\t']);
        }
        trimmed.push_str(content);
        trimmed.push_str(end);
    }
    trimmed
}

/// `state.wrap`: a line break between the nodes, and around them when `loose`.
fn wrap(nodes: Vec<Node>, loose: bool) -> Vec<Node> {
    let mut wrapped = Vec::with_capacity(nodes.len() * 2 + 1);
    if loose {
        wrapped.push(Node::text("\n"));
    }
    let is_empty = nodes.is_empty();
    for (index, node) in nodes.into_iter().enumerate() {
        if index > 0 {
            wrapped.push(Node::text("\n"));
        }
        wrapped.push(node);
    }
    if loose && !is_empty {
        wrapped.push(Node::text("\n"));
    }
    wrapped
}

fn is_paragraph(node: &Node) -> bool {
    matches!(node, Node::Element(element) if element.tag_name == "p")
}

/// The paragraph the box of a task stands in. comrak takes it away when it holds nothing else, and then a later
/// one is the first.
fn task_paragraph<'parts, 'nodes>(
    parts: &'parts mut Vec<Node>,
    item: &'nodes AstNode<'nodes>,
    task: &NodeTaskItem,
) -> Option<&'parts mut Node> {
    let line = task.symbol_sourcepos.start.line;
    let first = item.first_child();
    if first.is_none_or(|first| first.data().sourcepos.start.line > line) {
        parts.insert(0, element("p", Vec::new()));
    }
    parts.first_mut()
}

/// `list-item.js`. An item with a box begins with a paragraph. `loose` puts each paragraph of the item in a `p`.
fn list_item(mut parts: Vec<Node>, checked: Option<bool>, loose: bool) -> Node {
    let mut properties = Properties::new();
    if let Some(is_checked) = checked
        && let Some(Node::Element(paragraph)) = parts.first_mut()
    {
        let checkbox = Properties::from_iter([
            ("type".to_owned(), "checkbox".into()),
            ("checked".to_owned(), PropertyValue::Flag(is_checked)),
            ("disabled".to_owned(), PropertyValue::Flag(true)),
        ]);
        let children = [element_with("input", checkbox, Vec::new()), Node::text(" ")];
        paragraph.children.splice(0..0, children);
        properties.insert("className".to_owned(), names(&["task-list-item"]));
    }
    let ends_in_line_break = parts
        .last()
        .is_some_and(|tail| loose || !is_paragraph(tail));
    let mut children = Vec::new();
    for (index, part) in parts.into_iter().enumerate() {
        if loose || index > 0 || !is_paragraph(&part) {
            children.push(Node::text("\n"));
        }
        match part {
            Node::Element(paragraph) if !loose && paragraph.tag_name == "p" => {
                children.extend(paragraph.children);
            }
            part => children.push(part),
        }
    }
    if ends_in_line_break {
        children.push(Node::text("\n"));
    }
    element_with("li", properties, children)
}

fn code_block(code: &NodeCodeBlock) -> Node {
    let mut properties = Properties::new();
    if let Some(language) = code.info.split_whitespace().next() {
        properties.insert(
            "className".to_owned(),
            names(&[&format!("language-{language}")]),
        );
    }
    // One empty line is an empty text for remark. The last line of the others ends in `\n`, whatever stood there.
    let mut value = without_line_end(&code.literal).to_owned();
    if !value.is_empty() {
        value.push('\n');
    }
    let code = element_with("code", properties, vec![Node::text(value)]);
    element("pre", vec![code])
}

/// The text without the line break at its end.
fn without_line_end(text: &str) -> &str {
    let text_before = text.strip_suffix('\n').unwrap_or(text);
    text_before.strip_suffix('\r').unwrap_or(text_before)
}

fn heading_tag(level: u8) -> &'static str {
    match level {
        1 => "h1",
        2 => "h2",
        3 => "h3",
        4 => "h4",
        5 => "h5",
        _ => "h6",
    }
}

fn picture(image: &NodeLink, alt: String) -> Node {
    let mut properties = address("src", image);
    let title = properties.shift_remove("title");
    properties.insert("alt".to_owned(), PropertyValue::Text(alt));
    if let Some(title) = title {
        properties.insert("title".to_owned(), title);
    }
    element_with("img", properties, Vec::new())
}

/// The text in a node, without any markup. It is what an image shows without its picture.
fn plain_text<'nodes>(parent: &'nodes AstNode<'nodes>) -> String {
    let mut plain = String::new();
    for node in parent.descendants().skip(1) {
        match &node.data().value {
            NodeValue::Text(text) => plain.push_str(text),
            NodeValue::SoftBreak => plain.push('\n'),
            NodeValue::Code(code) => plain.push_str(&code.literal),
            NodeValue::HtmlInline(html) => plain.push_str(html),
            NodeValue::CodeBlock(code) => plain.push_str(&code.literal),
            NodeValue::HtmlBlock(html) => plain.push_str(&html.literal),
            _ => {}
        }
    }
    plain
}

/// The address of a link or picture, and its title when that is not empty.
fn address(property: &str, link: &NodeLink) -> Properties {
    let mut properties =
        Properties::from_iter([(property.to_owned(), text(normalize_uri(&link.url)))]);
    if !link.title.is_empty() {
        properties.insert("title".to_owned(), text(link.title.clone()));
    }
    properties
}

/// The name by which a footnote is found, whatever its case.
fn footnote_id(name: &str) -> String {
    name.to_lowercase().to_uppercase().to_lowercase()
}

/// `normalizeUri`: percent-encodes what an address may not hold. An encoded character stays as it is.
fn normalize_uri(url: &str) -> String {
    let bytes = url.as_bytes();
    let is_alphanumeric = |index: usize| bytes.get(index).is_some_and(u8::is_ascii_alphanumeric);
    let mut safe = String::with_capacity(url.len());
    for (index, byte) in bytes.iter().enumerate() {
        let stays = match byte {
            b'%' => is_alphanumeric(index + 1) && is_alphanumeric(index + 2),
            b'!' | b'#' | b'$' | b'_' | b'~' | b'=' => true,
            b'&'..=b';' | b'?'..=b'Z' | b'a'..=b'z' => true,
            _ => false,
        };
        if stays {
            safe.push(char::from(*byte));
        } else {
            // Writing to a string never fails.
            let _ = write!(safe, "%{byte:02X}");
        }
    }
    safe
}

fn element(tag_name: &str, children: Vec<Node>) -> Node {
    element_with(tag_name, Properties::new(), children)
}

fn element_with(tag_name: &str, properties: Properties, children: Vec<Node>) -> Node {
    Node::Element(Element {
        tag_name: tag_name.to_owned(),
        properties,
        children,
    })
}

fn link_to(url: &str, shown: String) -> Node {
    let properties = Properties::from_iter([("href".to_owned(), text(normalize_uri(url)))]);
    element_with("a", properties, vec![Node::text(shown)])
}

fn raw(html: &str) -> Node {
    Node::Raw {
        value: html.to_owned(),
    }
}

fn text(value: String) -> PropertyValue {
    PropertyValue::Text(value)
}

fn number(value: usize) -> PropertyValue {
    // A list starts at 999,999,999 at most.
    PropertyValue::Number(u32::try_from(value).unwrap_or(u32::MAX).into())
}

fn names(names: &[&str]) -> PropertyValue {
    PropertyValue::List(
        names
            .iter()
            .map(|name| ListItem::Text((*name).to_owned()))
            .collect(),
    )
}

/// An address up to where only punctuation follows. A bracket that closes one in it is a part of it, but only when it
/// comes first: `(x)` and `(x`, never `(x.)`.
fn without_trail(address: &str) -> &str {
    const TRAIL: [char; 13] = [
        ']', '~', '!', '"', '\'', ')', '*', ',', '.', ':', ';', '?', '_',
    ];
    let end = address.trim_end_matches(TRAIL).len();
    let (known, trail) = address.split_at(end);
    let open = known
        .matches('(')
        .count()
        .saturating_sub(known.matches(')').count());
    let closing = trail.bytes().take(open).take_while(|&byte| byte == b')');
    &address[..end + closing.count()]
}
