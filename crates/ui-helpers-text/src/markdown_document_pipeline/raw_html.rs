//! Parses the HTML inside a document together with the elements markdown made: `hast-util-raw`.
//!
//! The original hands parse5 one token at a time: a start and an end tag for an element, characters for
//! text, and whatever its tokenizer reads from a raw node. Here html5ever builds the tree from the same
//! tokens. [`Builder`] holds the places where parse5 8.1.1 answers differently.
//!
//! Two differences are left, both in HTML a document hardly holds. Neither loses text:
//!
//! - Rows and cells with no `<table>` around them, and text between them, can come out in another order.
//! - A `<p>` inside MathML's `<annotation-xml>` closes a `<p>` around the `<math>`.
//!
//! A document whose first node is an `html` element is not handled as a whole page, as `hast-util-raw`
//! would. Markdown never makes one.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use html5ever::buffer_queue::BufferQueue;
use html5ever::interface::tree_builder::{ElementFlags, NodeOrText, QuirksMode, Tracer, TreeSink};
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::states::{RawKind, State};
use html5ever::tokenizer::{
    CharacterTokens, CommentToken, EOFToken, EndTag, StartTag, Tag, TagKind, TagToken, Token, TokenSink,
    TokenSinkResult, Tokenizer, TokenizerOpts,
};
use html5ever::tree_builder::{TreeBuilder, TreeBuilderOpts};
use html5ever::{Attribute, LocalName, QualName, TokenizerResult, local_name, ns};

use super::properties::{Space, add_attribute, to_attributes};
use super::tree::{Element, ListItem, Node, Properties, PropertyValue};
use super::{MAX_DEPTH, PipelineError};

/// `children` with every raw node parsed and the nesting put right, as a browser would.
pub(super) fn parse_raw_nodes(children: &[Node]) -> Result<Vec<Node>, PipelineError> {
    let mut parser = Parser {
        builder: Rc::new(Builder::new()),
        tokenizer: None,
    };
    parser.feed_all(children, 0)?;
    parser.end_raw();
    parser.builder.tree.sink.finished()
}

struct Parser {
    builder: Rc<Builder>,
    /// Reads raw nodes. It ends at the first node that is not one, so a tag cannot start in one raw node
    /// and end after an element.
    tokenizer: Option<Tokenizer<Tokens>>,
}

impl Parser {
    fn feed_all(&mut self, children: &[Node], depth: usize) -> Result<(), PipelineError> {
        if depth > MAX_DEPTH {
            return Err(PipelineError::TooDeep);
        }
        for (index, child) in children.iter().enumerate() {
            match child {
                Node::Element(element) => {
                    self.start_tag(element);
                    self.feed_all(&element.children, depth + 1)?;
                    self.end_tag(element);
                }
                Node::Text { value } => {
                    self.end_raw();
                    if !value.is_empty() {
                        self.builder.process(CharacterTokens(value.as_str().into()));
                    }
                }
                Node::Comment { value } => {
                    self.end_raw();
                    self.builder.process(CommentToken(value.as_str().into()));
                }
                Node::Raw { value } => {
                    let is_last = !matches!(children.get(index + 1), Some(Node::Raw { .. }));
                    self.raw(if is_last {
                        value
                    } else {
                        self.builder.read_by_parse5(value)
                    });
                }
            }
        }
        Ok(())
    }

    fn raw(&mut self, html: &str) {
        let builder = &self.builder;
        let tokenizer = self.tokenizer.get_or_insert_with(|| {
            let options = TokenizerOpts {
                discard_bom: false,
                initial_state: Some(match builder.content.get() {
                    Content::Markup => State::Data,
                    Content::RawText(kind) => State::RawData(kind),
                    Content::Plaintext => State::Plaintext,
                }),
                last_start_tag_name: Some(builder.last_start_tag.borrow().to_string()),
                ..TokenizerOpts::default()
            };
            Tokenizer::new(Tokens(Rc::clone(builder)), options)
        });
        let input = BufferQueue::default();
        input.push_back(html.into());
        while !matches!(tokenizer.feed(&input), TokenizerResult::Done) {}
    }

    fn end_raw(&mut self) {
        if let Some(tokenizer) = self.tokenizer.take() {
            self.builder.waits_for_end_tag.set(false);
            tokenizer.end();
        }
    }

    fn start_tag(&mut self, element: &Element) {
        self.end_raw();
        if matches!(self.builder.content.get(), Content::Plaintext) {
            return;
        }
        let name = element.tag_name.to_lowercase();
        let space = match self.builder.current_element() {
            Some(current) if current.name.ns == ns!(svg) => Space::Svg,
            Some(current) if current.name.ns == ns!(mathml) => Space::Html,
            _ if name == "svg" => Space::Svg,
            _ => Space::Html,
        };
        let attributes = to_attributes(space, &element.properties)
            .into_iter()
            .map(|(name, value)| Attribute {
                name: QualName::new(None, ns!(), name.into()),
                value: value.into(),
            })
            .collect();
        self.builder
            .process(tag(StartTag, name.as_str().into(), attributes));
        // Also when the tag was ignored, so a `<br>` in an open `<textarea>` keeps `</textarea>` as text.
        *self.builder.last_start_tag.borrow_mut() = name.as_str().into();
    }

    fn end_tag(&mut self, element: &Element) {
        self.end_raw();
        let name = element.tag_name.to_lowercase();
        if VOID_ELEMENTS.contains(&name.as_str()) && !self.builder.is_in_foreign_element() {
            return;
        }
        if !matches!(self.builder.content.get(), Content::Plaintext) {
            self.builder
                .process(tag(EndTag, name.as_str().into(), Vec::new()));
        }
    }
}

const VOID_ELEMENTS: &[&str] = &[
    "area", "base", "basefont", "bgsound", "br", "col", "command", "embed", "frame", "hr", "image", "img",
    "input", "keygen", "link", "meta", "param", "source", "track", "wbr",
];

const fn tag(kind: TagKind, name: LocalName, attrs: Vec<Attribute>) -> Token {
    TagToken(Tag {
        kind,
        name,
        self_closing: false,
        attrs,
        had_duplicate_attributes: false,
    })
}

/// Passes what the tokenizer reads on to the builder. A tokenizer ends with every run of raw nodes, and
/// the document does not, so its end stops here.
struct Tokens(Rc<Builder>);

impl TokenSink for Tokens {
    type Handle = Handle;

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<Handle> {
        match &token {
            EOFToken => return TokenSinkResult::Continue,
            TagToken(tag) if tag.kind == StartTag => {
                self.0.drops_line_break.set(DropsLineBreak::No);
                *self.0.last_start_tag.borrow_mut() = tag.name.clone();
            }
            _ => {}
        }
        self.0.process(token);
        match self.0.content.get() {
            Content::Markup => TokenSinkResult::Continue,
            Content::RawText(kind) if self.0.has_just_opened.take() => TokenSinkResult::RawData(kind),
            Content::Plaintext if self.0.has_just_opened.take() => TokenSinkResult::Plaintext,
            Content::RawText(_) | Content::Plaintext => TokenSinkResult::Continue,
        }
    }

    fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
        self.0.is_in_foreign_element()
    }
}

/// How the parser reads what comes next.
#[derive(Clone, Copy)]
enum Content {
    Markup,
    /// Inside `<textarea>`, `<style>` and the like, up to the next end tag.
    RawText(RawKind),
    /// After `<plaintext>`, which nothing ends.
    Plaintext,
}

/// html5ever's tree builder, with parse5's answers where the two differ:
///
/// - Inside `<select>`, parse5 drops every tag but `option`, `optgroup`, `hr`, `script` and `template`.
///   html5ever follows a later standard and keeps them.
/// - An open `<textarea>` takes text up to any end tag, the end of an element from markdown included.
///   html5ever does not expect a start tag or a comment there.
/// - The line break right after `<pre>` or `<textarea>` is dropped. parse5 also drops the one after
///   `<pre><code>` when that `code` came from markdown, not from HTML in it. html5ever does not.
struct Builder {
    tree: TreeBuilder<Handle, Sink>,
    content: Cell<Content>,
    /// Whether `content` changed with the last token, which the tokenizer has to hear.
    has_just_opened: Cell<bool>,
    /// The element raw text goes into.
    raw_text_target: RefCell<Option<Handle>>,
    drops_line_break: Cell<DropsLineBreak>,
    /// See [`Self::read_by_parse5`].
    waits_for_end_tag: Cell<bool>,
    last_start_tag: RefCell<LocalName>,
}

impl Builder {
    fn new() -> Self {
        let sink = Sink::default();
        let document = sink.add(None, Kind::Document);
        let context_name = QualName::new(None, ns!(html), local_name!("template"));
        let context = sink.create_element(context_name, Vec::new(), ElementFlags::default());
        debug_assert_eq!((document.id, context.id), (DOCUMENT, CONTEXT));
        let options = TreeBuilderOpts {
            scripting_enabled: false,
            ..TreeBuilderOpts::default()
        };
        Self {
            tree: TreeBuilder::new_for_fragment(sink, context, None, options),
            content: Cell::new(Content::Markup),
            has_just_opened: Cell::new(false),
            raw_text_target: RefCell::default(),
            drops_line_break: Cell::default(),
            waits_for_end_tag: Cell::default(),
            last_start_tag: RefCell::new(local_name!("")),
        }
    }

    fn process(&self, token: Token) {
        if matches!(&token, CommentToken(_)) || matches!(&token, TagToken(tag) if tag.kind == EndTag) {
            self.drops_line_break.set(DropsLineBreak::No);
        }
        match (self.content.get(), &token) {
            (Content::Markup, TagToken(tag)) => match self.in_select(tag) {
                InSelect::Keep => self.send(token),
                InSelect::Drop => {}
                InSelect::Close => self.close_select(),
                InSelect::CloseFirst => {
                    self.close_select();
                    self.process(token);
                }
            },
            (Content::RawText(_), TagToken(tag)) if tag.kind == EndTag => {
                self.content.set(Content::Markup);
                self.send(token);
            }
            (Content::RawText(_) | Content::Plaintext, TagToken(_)) => {}
            (Content::RawText(_), CommentToken(text)) => {
                let comment = self.tree.sink.create_comment(text.clone());
                if let Some(target) = self.raw_text_target.borrow().as_ref() {
                    self.tree.sink.append(target, NodeOrText::AppendNode(comment));
                }
            }
            (_, CharacterTokens(text)) => {
                // html5ever drops the line break itself when nothing came between.
                let drops = self.drops_line_break.take() == DropsLineBreak::Later && text.starts_with('\n');
                let text = if drops {
                    text.subtendril(1, text.len32() - 1)
                } else {
                    text.clone()
                };
                self.send(CharacterTokens(text));
            }
            _ => self.send(token),
        }
    }

    /// The part of a raw node parse5 gets to when another raw node comes right after it.
    ///
    /// Kept from the original: in an open `<title>` it waits for more text before it decides on the end tag
    /// `</td>`, which is shorter than `title`. The next node takes the text it waited with away.
    fn read_by_parse5<'a>(&self, html: &'a str) -> &'a str {
        if !matches!(self.content.get(), Content::RawText(_)) {
            return html;
        }
        let is_short = |text: &str| text.len() < self.last_start_tag.borrow().len();
        if self.waits_for_end_tag.get() && is_short(html) {
            return "";
        }
        let waits = html.strip_prefix("</").is_some_and(|name| {
            name.starts_with(|first: char| first.is_ascii_alphabetic()) && is_short(name)
        });
        self.waits_for_end_tag.set(waits);
        if waits { "</" } else { html }
    }

    fn send(&self, token: Token) {
        let opens = matches!(&token, TagToken(tag) if tag.kind == StartTag && matches!(&*tag.name, "pre" | "listing" | "textarea"));
        let created_before = self.tree.sink.nodes.borrow().len();
        if self.drops_line_break.get() == DropsLineBreak::Next {
            self.drops_line_break.set(DropsLineBreak::Later);
        }
        let result = self.tree.process_token(token, 1);
        if opens && self.tree.sink.has_opened_html(created_before) {
            self.drops_line_break.set(DropsLineBreak::Next);
        }
        let content = match result {
            TokenSinkResult::RawData(kind) => Content::RawText(kind),
            TokenSinkResult::Plaintext => Content::Plaintext,
            // No script runs, and the text is already decoded.
            TokenSinkResult::Continue
            | TokenSinkResult::Script(_)
            | TokenSinkResult::EncodingIndicator(_) => {
                return;
            }
        };
        self.content.set(content);
        self.has_just_opened.set(true);
        *self.raw_text_target.borrow_mut() = self.tree.sink.last_created.borrow().clone();
    }

    fn close_select(&self) {
        self.send(tag(EndTag, local_name!("select"), Vec::new()));
    }

    /// The innermost open element.
    fn current_element(&self) -> Option<Handle> {
        // The builder keeps its stack to itself, but looks at the name of its top for this answer.
        let _ = self
            .tree
            .adjusted_current_node_present_but_not_in_html_namespace();
        self.tree.sink.last_named.borrow().clone()
    }

    /// parse5's `inForeignNode`: in SVG or MathML, and not where HTML may start again.
    fn is_in_foreign_element(&self) -> bool {
        self.current_element()
            .is_some_and(|current| current.name.ns != ns!(html) && !self.tree.sink.takes_html(&current))
    }

    /// What parse5's "in select" and "in select in table" modes do with a tag.
    fn in_select(&self, tag: &Tag) -> InSelect {
        if !self.tree.sink.has_select.get() {
            return InSelect::Keep;
        }
        let open = OpenElements::default();
        self.tree.trace_handles(&open);
        let open = open.0.into_inner();
        let Some(select) = open
            .iter()
            .rposition(|name| *name == local_name!("select") || *name == local_name!("template"))
        else {
            return InSelect::Keep;
        };
        if open.get(select) == Some(&local_name!("template")) {
            return InSelect::Keep;
        }
        let around = || {
            open.iter()
                .take(select)
                .rev()
                .take_while(|name| **name != local_name!("template"))
        };
        let is_table_tag = is_table_tag(&tag.name);
        if is_table_tag && around().next().is_some() {
            let is_open = || {
                around().find(|name| **name == tag.name || **name == local_name!("table")) == Some(&tag.name)
            };
            return if tag.kind == StartTag || is_open() {
                InSelect::CloseFirst
            } else {
                InSelect::Drop
            };
        }
        match (tag.kind, &*tag.name) {
            (StartTag, "option" | "optgroup" | "hr" | "script" | "template")
            | (EndTag, "option" | "optgroup" | "template") => InSelect::Keep,
            (_, "select") => InSelect::Close,
            (StartTag, "input" | "keygen" | "textarea") => InSelect::CloseFirst,
            _ => InSelect::Drop,
        }
    }
}

/// Whether a line break at the start of the next text is dropped, for it follows a `<pre>`.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum DropsLineBreak {
    #[default]
    No,
    /// Nothing came after the `<pre>`, so html5ever drops it too.
    Next,
    /// Only start tags of markdown's elements came after it.
    Later,
}

enum InSelect {
    Keep,
    Drop,
    /// The tag only closes the `<select>`.
    Close,
    /// The tag closes the `<select>` and is then read again.
    CloseFirst,
}

fn is_table_tag(name: &LocalName) -> bool {
    matches!(
        &**name,
        "caption" | "table" | "tbody" | "tfoot" | "thead" | "tr" | "td" | "th"
    )
}

/// The names of the open elements a `<select>` depends on, outermost first.
#[derive(Default)]
struct OpenElements(RefCell<Vec<LocalName>>);

impl Tracer for OpenElements {
    type Handle = Handle;

    /// Called for every open element first, and then for some that may be closed. None of those is a
    /// table part, a `select` or a `template`, other than the context.
    fn trace_handle(&self, handle: &Handle) {
        let QualName { ns, local, .. } = &*handle.name;
        let matters =
            *local == local_name!("select") || *local == local_name!("template") || is_table_tag(local);
        if handle.id != CONTEXT && *ns == ns!(html) && matters {
            self.0.borrow_mut().push(local.clone());
        }
    }
}

/// A node by its place in [`Sink::nodes`].
#[derive(Clone)]
struct Handle {
    id: usize,
    name: Rc<QualName>,
}

const DOCUMENT: usize = 0;
/// The `template` the document is parsed as the contents of.
const CONTEXT: usize = 1;

struct Slot {
    parent: Option<usize>,
    children: Vec<usize>,
    kind: Kind,
}

enum Kind {
    Document,
    Element {
        name: Rc<QualName>,
        attributes: Vec<Attribute>,
        /// Where a `template` keeps what is inside it.
        contents: Option<Handle>,
    },
    Text(String),
    Comment(String),
}

/// The tree while it is built. The nodes sit in one list, so a deep document is not freed by recursion.
#[derive(Default)]
struct Sink {
    nodes: RefCell<Vec<Slot>>,
    last_created: RefCell<Option<Handle>>,
    last_named: RefCell<Option<Handle>>,
    has_select: Cell<bool>,
}

impl Sink {
    fn add(&self, name: Option<Rc<QualName>>, kind: Kind) -> Handle {
        let mut nodes = self.nodes.borrow_mut();
        nodes.push(Slot {
            parent: None,
            children: Vec::new(),
            kind,
        });
        Handle {
            id: nodes.len() - 1,
            name: name.unwrap_or_else(|| Rc::new(QualName::new(None, ns!(), local_name!("")))),
        }
    }

    /// Puts `child` into `parent` at `index`, or adds its text to the text just before that place.
    fn insert(&self, parent: usize, index: usize, child: NodeOrText<Handle>) {
        let id = match child {
            NodeOrText::AppendNode(node) => node.id,
            NodeOrText::AppendText(text) => {
                let mut nodes = self.nodes.borrow_mut();
                let before = index
                    .checked_sub(1)
                    .and_then(|before| nodes.get(parent)?.children.get(before).copied());
                if let Some(Slot {
                    kind: Kind::Text(existing),
                    ..
                }) = before.and_then(|before| nodes.get_mut(before))
                {
                    existing.push_str(&text);
                    return;
                }
                drop(nodes);
                self.add(None, Kind::Text(text.to_string())).id
            }
        };
        let mut nodes = self.nodes.borrow_mut();
        if let Some(node) = nodes.get_mut(id) {
            node.parent = Some(parent);
        }
        if let Some(parent) = nodes.get_mut(parent) {
            parent.children.insert(index.min(parent.children.len()), id);
        }
    }

    /// Whether the newest element is newer than the first `nodes` nodes, and is HTML.
    fn has_opened_html(&self, nodes: usize) -> bool {
        self.last_created
            .borrow()
            .as_ref()
            .is_some_and(|created| created.id >= nodes && created.name.ns == ns!(html))
    }

    fn children_of(&self, id: usize) -> Vec<usize> {
        self.nodes
            .borrow()
            .get(id)
            .map(|node| node.children.clone())
            .unwrap_or_default()
    }

    fn parent_of(&self, id: usize) -> Option<usize> {
        self.nodes.borrow().get(id)?.parent
    }

    fn detach(&self, id: usize) {
        let mut nodes = self.nodes.borrow_mut();
        let parent = nodes.get_mut(id).and_then(|node| node.parent.take());
        if let Some(parent) = parent.and_then(|parent| nodes.get_mut(parent)) {
            parent.children.retain(|&child| child != id);
        }
    }

    /// Whether an SVG or MathML element is one HTML may start again in.
    fn takes_html(&self, element: &Handle) -> bool {
        let QualName { ns, local, .. } = &*element.name;
        if *ns == ns!(svg) {
            return matches!(&**local, "foreignObject" | "desc" | "title");
        }
        matches!(&**local, "mi" | "mo" | "mn" | "ms" | "mtext")
            || self.is_mathml_annotation_xml_integration_point(element)
    }

    fn finished(&self) -> Result<Vec<Node>, PipelineError> {
        let nodes = self.nodes.borrow();
        let root = nodes
            .get(DOCUMENT)
            .and_then(|document| nodes.get(*document.children.first()?));
        root.map_or(Ok(Vec::new()), |root| to_nodes(&nodes, &root.children, 0))
    }
}

fn to_nodes(nodes: &[Slot], children: &[usize], depth: usize) -> Result<Vec<Node>, PipelineError> {
    if depth > MAX_DEPTH {
        return Err(PipelineError::TooDeep);
    }
    // A loop, for an iterator chain takes several times the stack for each level.
    let mut result = Vec::with_capacity(children.len());
    for child in children.iter().filter_map(|&child| nodes.get(child)) {
        result.push(match &child.kind {
            Kind::Text(value) => Node::text(value),
            Kind::Comment(value) => Node::Comment { value: value.clone() },
            Kind::Element { name, attributes, .. } => {
                let children = to_nodes(nodes, &child.children, depth + 1)?;
                to_element(name, attributes, children)
            }
            Kind::Document => continue,
        });
    }
    Ok(result)
}

/// What `hastscript` makes of a parsed element.
///
/// A `template` keeps its contents to itself. Nothing after this step looks there, so they are gone.
fn to_element(name: &QualName, attributes: &[Attribute], children: Vec<Node>) -> Node {
    let space = if name.ns == ns!(svg) {
        Space::Svg
    } else {
        Space::Html
    };
    let (tag_name, mut properties) = parse_selector(&name.local);
    for attribute in attributes {
        let local = &attribute.name.local;
        let name = match &attribute.name.prefix {
            Some(prefix) if !prefix.is_empty() => Cow::Owned(format!("{prefix}:{local}")),
            _ => Cow::Borrowed(&**local),
        };
        add_attribute(space, &mut properties, &name, &attribute.value);
    }
    Node::Element(Element {
        tag_name: tag_name.to_lowercase(),
        properties,
        children,
    })
}

/// `hastscript` reads a tag's name as a selector, so `<p.note#top>` is a paragraph with a class and an id.
fn parse_selector(selector: &str) -> (&str, Properties) {
    let mut properties = Properties::new();
    let mut tag_name = None;
    let mut previous = None;
    for part in selector.split_inclusive(['#', '.']) {
        let next = part.chars().next_back().filter(|last| matches!(last, '#' | '.'));
        let value = part.strip_suffix(['#', '.']).unwrap_or(part);
        if !value.is_empty() {
            match previous {
                None => tag_name = Some(value),
                Some('#') => {
                    properties.insert("id".to_owned(), value.into());
                }
                Some(_) => {
                    let classes = properties
                        .entry("className".to_owned())
                        .or_insert_with(|| PropertyValue::List(Vec::new()));
                    if let PropertyValue::List(classes) = classes {
                        classes.push(ListItem::Text(value.to_owned()));
                    }
                }
            }
        }
        previous = next.or(previous);
    }
    (tag_name.unwrap_or("div"), properties)
}

impl TreeSink for Sink {
    type Handle = Handle;
    type Output = ();
    type ElemName<'a> = &'a QualName;

    fn finish(self) {}

    fn parse_error(&self, _message: Cow<'static, str>) {}

    fn get_document(&self) -> Handle {
        Handle {
            id: DOCUMENT,
            name: Rc::new(QualName::new(None, ns!(), local_name!(""))),
        }
    }

    fn elem_name<'a>(&'a self, target: &'a Handle) -> &'a QualName {
        *self.last_named.borrow_mut() = Some(target.clone());
        &target.name
    }

    fn create_element(&self, name: QualName, attributes: Vec<Attribute>, flags: ElementFlags) -> Handle {
        if name.ns == ns!(html) && name.local == local_name!("select") {
            self.has_select.set(true);
        }
        let name = Rc::new(name);
        let contents = flags.template.then(|| self.add(None, Kind::Document));
        let element = self.add(
            Some(Rc::clone(&name)),
            Kind::Element {
                name,
                attributes,
                contents,
            },
        );
        *self.last_created.borrow_mut() = Some(element.clone());
        element
    }

    fn create_comment(&self, text: StrTendril) -> Handle {
        self.add(None, Kind::Comment(text.to_string()))
    }

    /// Only XML has these.
    fn create_pi(&self, _target: StrTendril, data: StrTendril) -> Handle {
        self.create_comment(data)
    }

    fn append(&self, parent: &Handle, child: NodeOrText<Handle>) {
        self.insert(parent.id, self.children_of(parent.id).len(), child);
    }

    fn append_based_on_parent_node(&self, element: &Handle, previous: &Handle, child: NodeOrText<Handle>) {
        if self.parent_of(element.id).is_some() {
            self.append_before_sibling(element, child);
        } else {
            self.append(previous, child);
        }
    }

    fn append_doctype_to_document(&self, _name: StrTendril, _public_id: StrTendril, _system_id: StrTendril) {}

    fn get_template_contents(&self, target: &Handle) -> Handle {
        match self.nodes.borrow().get(target.id) {
            Some(Slot {
                kind:
                    Kind::Element {
                        contents: Some(contents),
                        ..
                    },
                ..
            }) => contents.clone(),
            _ => target.clone(),
        }
    }

    fn same_node(&self, first: &Handle, second: &Handle) -> bool {
        first.id == second.id
    }

    fn set_quirks_mode(&self, _mode: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &Handle, child: NodeOrText<Handle>) {
        if let NodeOrText::AppendNode(node) = &child {
            self.detach(node.id);
        }
        let Some(parent) = self.parent_of(sibling.id) else {
            return;
        };
        let children = self.children_of(parent);
        let index = children.iter().position(|&child| child == sibling.id);
        self.insert(parent, index.unwrap_or(children.len()), child);
    }

    fn add_attrs_if_missing(&self, target: &Handle, added: Vec<Attribute>) {
        if let Some(Slot {
            kind: Kind::Element { attributes, .. },
            ..
        }) = self.nodes.borrow_mut().get_mut(target.id)
        {
            for attribute in added {
                if !attributes.iter().any(|existing| existing.name == attribute.name) {
                    attributes.push(attribute);
                }
            }
        }
    }

    fn remove_from_parent(&self, target: &Handle) {
        self.detach(target.id);
    }

    fn reparent_children(&self, node: &Handle, new_parent: &Handle) {
        let mut nodes = self.nodes.borrow_mut();
        let moved = nodes
            .get_mut(node.id)
            .map(|node| std::mem::take(&mut node.children))
            .unwrap_or_default();
        for &child in &moved {
            if let Some(child) = nodes.get_mut(child) {
                child.parent = Some(new_parent.id);
            }
        }
        if let Some(parent) = nodes.get_mut(new_parent.id) {
            parent.children.extend(moved);
        }
    }

    fn is_mathml_annotation_xml_integration_point(&self, handle: &Handle) -> bool {
        let nodes = self.nodes.borrow();
        let Some(Slot {
            kind: Kind::Element { name, attributes, .. },
            ..
        }) = nodes.get(handle.id)
        else {
            return false;
        };
        name.ns == ns!(mathml)
            && name.local == local_name!("annotation-xml")
            && attributes.iter().any(|attribute| {
                attribute.name.local == local_name!("encoding")
                    && ["text/html", "application/xhtml+xml"]
                        .iter()
                        .any(|kind| attribute.value.eq_ignore_ascii_case(kind))
            })
    }

    fn allow_declarative_shadow_roots(&self, _intended_parent: &Handle) -> bool {
        false
    }
}
