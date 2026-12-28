//! Markdown as elements: what agents and people write, and a document of a repository.
//!
//! In what they write, HTML is text. A document is drawn the way GitHub draws it, with the safe part of its
//! HTML, ids on its headings, and alerts.

use std::rc::Rc;

use dioxus::core::{DynamicNode, Template, TemplateAttribute, TemplateNode, spawn_forever};
use dioxus::prelude::*;
use futures_util::future::{FutureExt, LocalBoxFuture};
use kangentic_i18n::t;
use kangentic_markdown::markdown_alert_kinds::MarkdownAlertKind;
use kangentic_markdown::markdown_attributes::{attributes, text};
use kangentic_markdown::markdown_document_pipeline::{
    Element as MarkdownElement, ListItem, Node, PipelineError, PropertyValue, document_nodes,
};
use kangentic_markdown::markdown_nodes::markdown_nodes;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::git::image_kind_for_path;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    INFO, LIGHTBULB, MESSAGE_SQUARE_EXCLAMATION_POINT, OCTAGON_EXCLAMATION_POINT,
    TRIANGLE_EXCLAMATION_POINT,
};
use kangentic_ui_kit::link::use_core;
use kangentic_ui_utils_text::markdown_repo_link::{
    MarkdownHrefTarget, resolve_markdown_href, resolve_repo_asset_path,
};

use crate::Tooltip;
use crate::list_keys::unique_keys;
use crate::messages::open_external;
use crate::outside::{Outside, use_outside};

/// How many elements deep a text is drawn as elements. What lies deeper is drawn as its text. Each level is drawn
/// inside the one before it, and a page has a stack of 1 MB: in a debug build it ends the whole page between 200
/// and 250 quotes. The original draws 1,500 of them, and an error near 2,000.
const MAX_DRAWN_DEPTH: usize = 100;

/// What a caller answers later: nothing when it has none.
pub type Answer = LocalBoxFuture<'static, Result<Option<String>, CaughtError>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorScheme {
    Dark,
    Light,
}

/// What a document needs to follow its links and show its pictures. A callback keeps its identity while it is
/// the same one, so hand over a new one when what it reads has changed.
#[derive(Clone, PartialEq)]
pub struct MarkdownDocumentOptions {
    /// The document's own path in the repository, from which its links are read.
    pub base_file_path: String,
    /// The app's, not the computer's.
    pub color_scheme: ColorScheme,
    /// Whether a file can be opened from here.
    pub is_file_listed: Callback<String, bool>,
    /// Opens a file at an anchor.
    pub open_file: Callback<(String, Option<String>)>,
    pub scroll_to_anchor: Callback<String>,
    /// A picture of the repository as an address to show it by.
    pub load_image: Callback<String, Answer>,
    /// Code and its language as colored HTML.
    pub highlight: Callback<(String, String), Answer>,
}

/// Markdown. With `document_options` it is a document of a repository.
#[component]
pub fn MarkdownRenderer(
    #[props(into)] content: String,
    #[props(default)] class: String,
    document_options: Option<MarkdownDocumentOptions>,
) -> Element {
    if let Some(options) = document_options {
        return rsx! {
            MarkdownDocument { content, class, options }
        };
    }
    let nodes = markdown_nodes(&content, "user-content-");
    let gap = if class.is_empty() { "" } else { " " };
    rsx! {
        div { class: "markdown-body{gap}{class}", {draw_all(&nodes, false, 0)} }
    }
}

#[component]
fn MarkdownDocument(content: String, class: String, options: MarkdownDocumentOptions) -> Element {
    let nodes = use_memo(use_reactive!(|content| read_document(&content).map(Rc::new)));
    let mut shared = use_context_provider(|| Shared(Signal::new(options.clone())));
    if *shared.0.peek() != options {
        shared.0.set(options);
    }
    let nodes = nodes()?;
    let gap = if class.is_empty() { "" } else { " " };
    rsx! {
        div { class: "markdown-body markdown-document{gap}{class}", {draw_all(&nodes, true, 0)} }
    }
}

fn read_document(content: &str) -> Result<Vec<Node>, PipelineError> {
    document_nodes(&markdown_nodes(content, ""))
}

#[derive(Clone, Copy)]
struct Shared(Signal<MarkdownDocumentOptions>);

/// The options of the document around this. It is drawn again when they change.
fn use_document_options() -> MarkdownDocumentOptions {
    use_context::<Shared>().0.cloned()
}

fn draw_all(nodes: &[Node], is_document: bool, depth: usize) -> Element {
    let nodes = draw_keyed(nodes.iter().collect(), is_document, depth);
    rsx! {
        {nodes.into_iter()}
    }
}

/// Nodes side by side. As in the original, a node is known by its tag and its place among those of that tag, so
/// a picture or a block of code stays the one it is when a paragraph comes before it.
fn draw_keyed(nodes: Vec<&Node>, is_document: bool, depth: usize) -> Vec<Element> {
    let keys = unique_keys(nodes.iter().map(|node| match node {
        Node::Element(element) => element.tag_name.as_str(),
        // Not a tag. With one key in a list, every node of it needs one.
        _ => "#text",
    }));
    let draw = |(node, key)| {
        let drawn = draw(node, is_document, depth)?;
        Ok(VNode::new(
            Some(key),
            drawn.template,
            drawn.dynamic_nodes.clone(),
            drawn.dynamic_attrs.clone(),
        ))
    };
    nodes.into_iter().zip(keys).map(draw).collect()
}

fn draw(node: &Node, is_document: bool, depth: usize) -> Element {
    match node {
        Node::Text { value } | Node::Raw { value } => rsx! {
            {value.clone()}
        },
        Node::Comment { .. } => VNode::empty(),
        Node::Element(element) if depth >= MAX_DRAWN_DEPTH => rsx! {
            {all_text(element)}
        },
        Node::Element(element) => draw_element(element, is_document, depth),
    }
}

/// The text in an element, with the HTML that is shown as text.
fn all_text(element: &MarkdownElement) -> String {
    let mut text = String::new();
    let mut waiting: Vec<&Node> = element.children.iter().rev().collect();
    while let Some(node) = waiting.pop() {
        match node {
            Node::Text { value } | Node::Raw { value } => text.push_str(value),
            Node::Comment { .. } => {}
            Node::Element(element) => waiting.extend(element.children.iter().rev()),
        }
    }
    text
}

fn draw_children(element: &MarkdownElement, is_document: bool, depth: usize) -> Element {
    let is_table = matches!(
        element.tag_name.as_str(),
        "table" | "tbody" | "thead" | "tfoot" | "tr"
    );
    // React wants no text between the parts of a table.
    let is_drawn =
        |node: &&Node| !matches!(node, Node::Text { value } if is_table && value.trim().is_empty());
    let nodes = draw_keyed(
        element.children.iter().filter(is_drawn).collect(),
        is_document,
        depth + 1,
    );
    rsx! {
        {nodes.into_iter()}
    }
}

fn draw_element(element: &MarkdownElement, is_document: bool, depth: usize) -> Element {
    let address = |property: &str| {
        text(element, property).map(|address| default_url_transform(&address).to_owned())
    };
    let children = draw_children(element, is_document, depth);
    match element.tag_name.as_str() {
        "table" => rsx! {
            div { class: "md-table-scroll",
                table { ..attributes(element, &[]), {children} }
            }
        },
        "a" if is_document => rsx! {
            DocumentLink { href: address("href"), attributes: attributes(element, &["href"]), {children} }
        },
        "a" => rsx! {
            WebLink { href: address("href"), attributes: attributes(element, &["href"]), {children} }
        },
        "img" if is_document => rsx! {
            DocumentImage {
                src: address("src"),
                alt: text(element, "alt"),
                attributes: attributes(element, &["src", "alt"]),
            }
        },
        "source" if is_document => rsx! {
            DocumentSource {
                src_set: text(element, "srcSet"),
                media: text(element, "media"),
                attributes: attributes(element, &["srcSet", "media"]),
            }
        },
        "div" if is_document => rsx! {
            DocumentDiv {
                alert: alert_kind(element),
                attributes: attributes(element, &["dataAlert"]),
                {children}
            }
        },
        "pre" if is_document => rsx! {
            DocumentCodeBlock { fenced: fenced_code(element), attributes: attributes(element, &[]), {children} }
        },
        "img" => {
            let mut attributes = attributes(element, &["src"]);
            // React leaves an empty address out.
            let source = address("src").filter(|source| !source.is_empty());
            attributes.push(Attribute::new("src", source, None, false));
            attributes.sort_by_key(|attribute| attribute.name);
            draw_tag(element, attributes, VNode::empty())
        }
        "blockquote" | "del" | "ins" | "q" if element.properties.contains_key("cite") => {
            let mut attributes = attributes(element, &["cite"]);
            attributes.push(Attribute::new("cite", address("cite"), None, false));
            attributes.sort_by_key(|attribute| attribute.name);
            draw_tag(element, attributes, children)
        }
        _ => draw_tag(element, attributes(element, &[]), children),
    }
}

/// Every tag a node can have, with one list of attributes and its children in it. `rsx!` wants a tag that is
/// known when it is compiled.
macro_rules! templates {
    ($tag:expr, [$($parent:literal)*], [$($void:literal)*]) => {
        match $tag {
            $($parent => Some((&Template {
                roots: &[TemplateNode::Element {
                    tag: $parent,
                    namespace: None,
                    attrs: &[TemplateAttribute::Dynamic { id: 0 }],
                    children: &[TemplateNode::Dynamic { id: 0 }],
                }],
                node_paths: &[&[0, 0]],
                attr_paths: &[&[0]],
            }, true)),)*
            $($void => Some((&Template {
                roots: &[TemplateNode::Element {
                    tag: $void,
                    namespace: None,
                    attrs: &[TemplateAttribute::Dynamic { id: 0 }],
                    children: &[],
                }],
                node_paths: &[],
                attr_paths: &[&[0]],
            }, false)),)*
            _ => None,
        }
    };
}

fn draw_tag(element: &MarkdownElement, attributes: Vec<Attribute>, children: Element) -> Element {
    #[rustfmt::skip]
    let template: Option<(&'static Template, bool)> = templates!(
        element.tag_name.as_str(),
        ["b" "blockquote" "code" "dd" "del" "details" "div" "dl" "dt" "em" "h1" "h2" "h3" "h4" "h5" "h6" "i" "ins"
         "kbd" "li" "ol" "p" "picture" "pre" "q" "rp" "rt" "ruby" "s" "samp" "section" "span" "strike" "strong"
         "sub" "summary" "sup" "tbody" "td" "tfoot" "th" "thead" "tr" "tt" "ul" "var"],
        ["br" "hr" "img" "input"]
    );
    // Neither reader leaves another tag.
    let Some((template, has_children)) = template else {
        return children;
    };
    let nodes: Box<[DynamicNode]> = if has_children {
        Box::new([children.into_dyn_node()])
    } else {
        Box::new([])
    };
    Ok(VNode::new(
        None,
        *template,
        nodes,
        Box::new([attributes.into_boxed_slice()]),
    ))
}

/// `defaultUrlTransform` of `react-markdown`: an address with a protocol that a page may run is empty.
#[must_use]
pub fn default_url_transform(url: &str) -> &str {
    let Some(colon) = url.find(':') else {
        return url;
    };
    let protocol = &url[..colon];
    let is_relative = protocol.contains(['/', '?', '#']);
    let is_safe = ["http", "https", "irc", "ircs", "mailto", "xmpp"]
        .iter()
        .any(|safe| safe.eq_ignore_ascii_case(protocol));
    if is_relative || is_safe { url } else { "" }
}

/// A link outside a document. It opens in the default browser.
///
/// The original writes a `node="[object Object]"` attribute on this one and on a table too, which means
/// nothing. It is left out.
#[component]
fn WebLink(href: Option<String>, attributes: Vec<Attribute>, children: Element) -> Element {
    let core = use_core();
    rsx! {
        a {
            href: href.clone(),
            onclick: move |event| {
                event.prevent_default();
                if let Some(href) = href.clone().filter(|href| !href.is_empty()) {
                    open_external(&core, href);
                }
            },
            ..attributes,
            {children}
        }
    }
}

#[component]
fn DocumentLink(href: Option<String>, attributes: Vec<Attribute>, children: Element) -> Element {
    let options = use_document_options();
    let core = use_core();
    let (path, anchor) = match resolve_markdown_href(href.as_deref(), &options.base_file_path) {
        MarkdownHrefTarget::None => {
            return rsx! {
                a { ..attributes, {children} }
            };
        }
        MarkdownHrefTarget::External { url } => {
            return rsx! {
                a {
                    href: url.clone(),
                    onclick: move |event| {
                        event.prevent_default();
                        open_external(&core, url.clone());
                    },
                    ..attributes,
                    {children}
                }
            };
        }
        MarkdownHrefTarget::Anchor { anchor } => (None, Some(anchor)),
        MarkdownHrefTarget::File { path, anchor } if path == options.base_file_path => {
            (None, anchor)
        }
        MarkdownHrefTarget::File { path, anchor } => (Some(path), anchor),
    };
    if let Some(path) = path
        .clone()
        .filter(|path| !options.is_file_listed.call(path.clone()))
    {
        return rsx! {
            Tooltip {
                label: t!("{path} has no changes in this view", path = path),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        class: "md-link-unlisted",
                        tabindex: "0",
                        "data-testid": "markdown-link-unlisted",
                        ..tip,
                        {children.clone()}
                    }
                },
            }
        };
    }
    rsx! {
        a {
            href,
            onclick: move |event| {
                event.prevent_default();
                match (path.clone(), anchor.clone()) {
                    (Some(path), anchor) => options.open_file.call((path, anchor)),
                    (None, Some(anchor)) => options.scroll_to_anchor.call(anchor),
                    (None, None) => {}
                }
            },
            // The middle button would open a window of its own.
            onauxclick: |event| event.prevent_default(),
            ..attributes,
            {children}
        }
    }
}

#[component]
fn MissingImage(alt: Option<String>) -> Element {
    rsx! {
        span { class: "md-image-missing", {alt} }
    }
}

/// A picture of the repository on its way.
#[derive(Clone, PartialEq)]
enum RepoImage {
    Loading,
    Missing,
    Loaded(String),
}

/// What came of an answer, or nothing for one that failed. The failure is reported even when nobody waits any
/// more, because the document has gone on to another picture.
fn answered(
    answer: Answer,
    outside: Rc<dyn Outside>,
    operation: &'static str,
) -> impl Future<Output = Option<String>> {
    let answer = async move {
        answer.await.unwrap_or_else(|error| {
            outside.report_renderer_failure("markdown", operation, &error);
            None
        })
    }
    .boxed_local()
    .shared();
    let to_the_end = answer.clone();
    spawn_forever(async move {
        to_the_end.await;
    });
    answer
}

/// `path` is `None` for a file that cannot be shown.
fn use_repo_image(path: Option<String>, load_image: Callback<String, Answer>) -> RepoImage {
    let outside = use_outside();
    let wanted = path.clone();
    // A newer one ends the one before it.
    let loaded = use_resource(use_reactive!(|(path, load_image)| {
        let outside = outside.clone();
        async move {
            let path = path?;
            let url = answered(load_image.call(path.clone()), outside, "image_load").await;
            Some((path, url))
        }
    }));
    let Some(wanted) = wanted else {
        return RepoImage::Missing;
    };
    match loaded().flatten() {
        Some((path, url)) if path == wanted => url.map_or(RepoImage::Missing, RepoImage::Loaded),
        _ => RepoImage::Loading,
    }
}

fn is_web_address(address: &str) -> bool {
    ["http://", "https://"].iter().any(|protocol| {
        address
            .get(..protocol.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(protocol))
    })
}

/// The path of a picture that can be shown.
fn readable(path: Option<&String>) -> Option<String> {
    path.filter(|path| image_kind_for_path(path).is_some())
        .cloned()
}

#[component]
fn DocumentImage(src: Option<String>, alt: Option<String>, attributes: Vec<Attribute>) -> Element {
    let options = use_document_options();
    let path = resolve_repo_asset_path(src.as_deref(), &options.base_file_path);
    let image = use_repo_image(readable(path.as_ref()), options.load_image);
    let source = if path.is_none() {
        let source = src.as_deref().unwrap_or_default().trim();
        if source.starts_with("//") {
            Some(format!("https:{source}"))
        } else if is_web_address(source) {
            Some(source.to_owned())
        } else {
            return rsx! {
                MissingImage { alt }
            };
        }
    } else {
        match image {
            RepoImage::Loading => None,
            RepoImage::Loaded(url) => Some(url),
            RepoImage::Missing => {
                return rsx! {
                    MissingImage { alt }
                };
            }
        }
    };
    rsx! {
        img { src: source, alt, ..attributes }
    }
}

/// `dark` for `(prefers-color-scheme: dark)`, and `None` for any other media query.
fn color_scheme_of(media: &str) -> Option<ColorScheme> {
    let query = media.trim().strip_prefix('(')?.strip_suffix(')')?;
    let (feature, scheme) = query.split_once(':')?;
    if !feature.trim().eq_ignore_ascii_case("prefers-color-scheme") {
        return None;
    }
    match scheme.trim().to_ascii_lowercase().as_str() {
        "dark" => Some(ColorScheme::Dark),
        "light" => Some(ColorScheme::Light),
        _ => None,
    }
}

fn web_only_src_set(src_set: &str) -> Option<String> {
    let candidates = src_set.split(',').map(str::trim);
    let kept: Vec<&str> = candidates
        .filter(|candidate| is_web_address(candidate))
        .collect();
    (!kept.is_empty()).then(|| kept.join(", "))
}

#[component]
fn DocumentSource(
    src_set: Option<String>,
    media: Option<String>,
    attributes: Vec<Attribute>,
) -> Element {
    let options = use_document_options();
    let scheme = media.as_deref().and_then(color_scheme_of);
    let src_set = src_set.unwrap_or_default();
    let mut candidates = src_set.split_whitespace();
    let path = match (candidates.next(), candidates.next()) {
        (_, Some(_)) => None,
        (only, None) => {
            resolve_repo_asset_path(Some(only.unwrap_or_default()), &options.base_file_path)
        }
    };
    let image = use_repo_image(readable(path.as_ref()), options.load_image);
    // The other theme's picture. The computer's own theme has no say.
    if scheme.is_some_and(|scheme| scheme != options.color_scheme) {
        return VNode::empty();
    }
    let source = match (path, image) {
        (None, _) => web_only_src_set(&src_set),
        (Some(_), RepoImage::Loaded(url)) => Some(url),
        (Some(_), _) => None,
    };
    let Some(source) = source else {
        return VNode::empty();
    };
    rsx! {
        source { "srcset": source, "media": media.filter(|_| scheme.is_none()), ..attributes }
    }
}

fn alert_kind(element: &MarkdownElement) -> Option<MarkdownAlertKind> {
    MarkdownAlertKind::from_name(&text(element, "dataAlert")?)
}

#[component]
fn DocumentDiv(
    alert: Option<MarkdownAlertKind>,
    attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let Some(kind) = alert else {
        return rsx! {
            div { ..attributes, {children} }
        };
    };
    let (class, icon, title) = match kind {
        MarkdownAlertKind::Note => (
            "markdown-alert markdown-alert-note",
            INFO,
            t!("Note", context: "markdown alert"),
        ),
        MarkdownAlertKind::Tip => (
            "markdown-alert markdown-alert-tip",
            LIGHTBULB,
            t!("Tip", context: "markdown alert"),
        ),
        MarkdownAlertKind::Important => (
            "markdown-alert markdown-alert-important",
            MESSAGE_SQUARE_EXCLAMATION_POINT,
            t!("Important", context: "markdown alert"),
        ),
        MarkdownAlertKind::Warning => (
            "markdown-alert markdown-alert-warning",
            TRIANGLE_EXCLAMATION_POINT,
            t!("Warning", context: "markdown alert"),
        ),
        MarkdownAlertKind::Caution => (
            "markdown-alert markdown-alert-caution",
            OCTAGON_EXCLAMATION_POINT,
            t!("Caution", context: "markdown alert"),
        ),
    };
    rsx! {
        div { class, "data-alert": kind.name(),
            p { class: "markdown-alert-title",
                Icon { icon, size: 16.0 }
                {title}
            }
            {children}
        }
    }
}

/// The code of a block and its language, when it names one.
fn fenced_code(block: &MarkdownElement) -> Option<(String, String)> {
    let code = block.children.iter().find_map(|child| match child {
        Node::Element(element) if element.tag_name == "code" => Some(element),
        _ => None,
    })?;
    let Some(PropertyValue::List(classes)) = code.properties.get("className") else {
        return None;
    };
    let language = classes.iter().find_map(|class| match class {
        ListItem::Text(class) => class.strip_prefix("language-"),
        ListItem::Number(_) => None,
    })?;
    let text = code.text_content();
    let text = text.strip_suffix('\n').unwrap_or(&text);
    Some((text.to_owned(), language.to_owned()))
}

/// A block of code, colored once `highlight` has answered.
#[component]
fn DocumentCodeBlock(
    fenced: Option<(String, String)>,
    attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let options = use_document_options();
    let outside = use_outside();
    let key = fenced
        .clone()
        .map(|(code, language)| (options.color_scheme, code, language));
    let (wanted, highlight) = (key.clone(), options.highlight);
    let highlighted = use_resource(use_reactive!(|(key, highlight)| {
        let outside = outside.clone();
        async move {
            let (scheme, code, language) = key?;
            let answer = highlight.call((code.clone(), language.clone()));
            let html = answered(answer, outside, "code_colorize").await;
            Some(((scheme, code, language), html))
        }
    }));
    let html = highlighted()
        .flatten()
        .filter(|(key, _)| wanted.as_ref() == Some(key))
        .and_then(|(_, html)| html);
    let (Some(html), Some((_, language))) = (html, fenced) else {
        return rsx! {
            pre { ..attributes, {children} }
        };
    };
    rsx! {
        pre { ..attributes,
            code { class: "language-{language}", dangerous_inner_html: html }
        }
    }
}
