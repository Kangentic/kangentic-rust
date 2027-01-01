//! The text of an answer, with the tasks it names as the marks of the board: `KnowledgeGraphChatText.tsx`.
//!
//! The agent writes Markdown and names a task by its ticket, `#561`. The rest is drawn as the Markdown it is.

mod tickets;
mod tree;

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use dioxus::core::AttributeValue;
use dioxus::prelude::*;
use kangentic_shared_types::KnowledgeGraphRelatedTask;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::markdown_nodes::markdown_nodes;
use kangentic_ui_common::messages::open_external;
use kangentic_ui_common::overlays::portal::Draw;
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_common::text::markdown_renderer::default_url_transform;
use kangentic_ui_kit::link::use_core;
use kangentic_ui_utils_text::markdown_document_pipeline::{
    Element as MarkdownElement, ListItem, Node, PropertyValue,
};

pub use tickets::{linkify_tickets, strip_protocol_line, ticket_of_fragment, ticket_ref};
pub use tree::{break_paths_at_slashes, keep_marks_with_punctuation};

/// How many elements deep an answer is drawn as elements, as in `markdown_renderer` of `ui-common`. What lies deeper is
/// drawn as its text, because a page has a stack of 1 MB.
const MAX_DRAWN_DEPTH: usize = 100;

/// The tasks an answer can name, by what it writes for them.
pub type TasksByTicket = Rc<BTreeMap<String, KnowledgeGraphRelatedTask>>;

/// The parts of an answer to draw.
#[must_use]
pub fn answer_nodes(
    text: &str,
    tasks_by_ticket: &BTreeMap<String, KnowledgeGraphRelatedTask>,
) -> Vec<Node> {
    // The projects in front of this answer's tickets: `mobile#88` has `mobile`.
    let prefixes: BTreeSet<String> = tasks_by_ticket
        .keys()
        .filter_map(|ticket| ticket.split_once('#'))
        .filter(|(prefix, _)| !prefix.is_empty())
        .map(|(prefix, _)| prefix.to_owned())
        .collect();
    let markdown = linkify_tickets(strip_protocol_line(text), &prefixes);
    let mut nodes = markdown_nodes(&markdown, "user-content-");
    keep_marks_with_punctuation(&mut nodes);
    break_paths_at_slashes(&mut nodes);
    nodes
}

#[component]
pub fn KnowledgeGraphChatText(
    text: String,
    /// A ticket that is not here stays text.
    tasks_by_ticket: TasksByTicket,
    onopentask: EventHandler<KnowledgeGraphRelatedTask>,
    /// The mark of a task that cannot be opened here is no control.
    #[props(into)]
    can_open_task: Draw<KnowledgeGraphRelatedTask, bool>,
    /// The project the graph is on. Its marks have no project's name, whatever the answer wrote.
    home_project_id: Option<String>,
) -> Element {
    let nodes = answer_nodes(&text, &tasks_by_ticket);
    let answer = Answer {
        tasks_by_ticket,
        onopentask,
        can_open_task,
        home_project_id,
    };
    rsx! {
        div {
            class: "markdown-body knowledge-graph-answer-body text-[13px] leading-[1.6] text-fg",
            "data-testid": "knowledge-graph-chat-answer",
            {answer.draw_all(nodes.iter(), 0)}
        }
    }
}

/// What the marks of an answer need.
struct Answer {
    tasks_by_ticket: TasksByTicket,
    onopentask: EventHandler<KnowledgeGraphRelatedTask>,
    can_open_task: Draw<KnowledgeGraphRelatedTask, bool>,
    home_project_id: Option<String>,
}

/// A `match` arm for each tag, since `rsx!` wants one that is known when it is compiled.
macro_rules! draw_tag {
    ($name:expr, $attributes:expr, $children:expr, [$($tag:ident)*], [$($empty:ident)*]) => {
        match $name {
            $(stringify!($tag) => rsx! { $tag { ..$attributes, {$children} } },)*
            $(stringify!($empty) => rsx! { $empty { ..$attributes } },)*
            // `markdown_nodes` makes no other.
            _ => $children,
        }
    };
}

impl Answer {
    /// A node is known by its tag and its place among those of that tag, so it stays the one it is while the answer
    /// grows.
    fn draw_all<'nodes>(&self, nodes: impl Iterator<Item = &'nodes Node>, depth: usize) -> Element {
        let nodes: Vec<&Node> = nodes
            .filter(|node| !matches!(node, Node::Text { value } if value.is_empty()))
            .collect();
        let keys = unique_keys(nodes.iter().map(|node| match node {
            Node::Element(element) => element.tag_name.as_str(),
            _ => "#text",
        }));
        let nodes = nodes.into_iter().zip(keys).map(|(node, key)| {
            let drawn = self.draw(node, depth);
            rsx! {
                Fragment { key: "{key}", {drawn} }
            }
        });
        rsx! {
            {nodes}
        }
    }

    fn draw(&self, node: &Node, depth: usize) -> Element {
        match node {
            // HTML is text here.
            Node::Text { value } | Node::Raw { value } => rsx! {
                {value.clone()}
            },
            Node::Comment { .. } => rsx! {},
            Node::Element(element) if depth >= MAX_DRAWN_DEPTH => rsx! {
                {element.text_content()}
            },
            Node::Element(element) => self.draw_element(element, depth),
        }
    }

    fn draw_element(&self, element: &MarkdownElement, depth: usize) -> Element {
        // React wants no text between the parts of a table.
        let is_table = matches!(
            element.tag_name.as_str(),
            "table" | "tbody" | "thead" | "tr"
        );
        let is_drawn = |node: &&Node| !matches!(node, Node::Text { value } if is_table && value.trim().is_empty());
        let children = self.draw_all(element.children.iter().filter(is_drawn), depth + 1);
        match element.tag_name.as_str() {
            // An answer never loads a picture. Its address is asked for as soon as the answer shows, so what somebody
            // wrote in an imported task could have the agent send data of the board out in one.
            "img" => match text(element, "alt").filter(|alt| !alt.is_empty()) {
                Some(alt) => rsx! {
                    span { {alt} }
                },
                None => rsx! {},
            },
            "a" => self.draw_link(element, children),
            name => {
                let attributes = attributes(element);
                draw_tag!(
                    name,
                    attributes,
                    children,
                    [blockquote code del em h1 h2 h3 h4 h5 h6 li ol p pre section span strong sup table tbody td th thead
                     tr ul],
                    [br hr input wbr]
                )
            }
        }
    }

    fn draw_link(&self, element: &MarkdownElement, children: Element) -> Element {
        let href = text(element, "href").map(|href| default_url_transform(&href).to_owned());
        let Some((ticket, prefix)) = href.as_deref().and_then(ticket_of_fragment) else {
            return rsx! {
                WebLink { href, attributes: attributes(element), {children} }
            };
        };
        let ticket = format!("{}#{ticket}", prefix.unwrap_or_default());
        let Some(task) = self.tasks_by_ticket.get(&ticket) else {
            return rsx! {
                span { {children} }
            };
        };
        // Its own project's have none, as everywhere else in the app.
        let project_name = prefix
            .filter(|_| task.project_id != self.home_project_id)
            .map(|prefix| {
                task.project_name
                    .clone()
                    .unwrap_or_else(|| prefix.to_owned())
            });
        rsx! {
            TicketMark {
                task: task.clone(),
                project_name,
                can_open: self.can_open_task.with(task.clone()),
                onopen: self.onopentask,
            }
        }
    }
}

/// The mark of a task. It has no margin and little padding, so that a comma after it stands at it as at a word.
#[component]
fn TicketMark(
    task: KnowledgeGraphRelatedTask,
    /// Of another project than the graph's.
    project_name: Option<String>,
    can_open: bool,
    onopen: EventHandler<KnowledgeGraphRelatedTask>,
) -> Element {
    rsx! {
        Tooltip {
            label: task.title.clone(),
            draw: move |tip: Vec<Attribute>| {
                let label = rsx! {
                    if let Some(name) = &project_name {
                        span { class: "font-normal text-fg-muted",
                            {name.clone()}
                            " "
                        }
                    }
                    "#"
                    if let Some(id) = task.display_id {
                        "{id}"
                    }
                };
                let opened = task.clone();
                if can_open {
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onopen.call(opened.clone()),
                            "data-testid": "knowledge-graph-chat-ticket",
                            class: "inline-block rounded bg-surface-control px-[3px] align-baseline text-[11.5px] font-semibold text-fg hover:bg-surface-hover cursor-pointer",
                            ..tip,
                            {label}
                        }
                    }
                } else {
                    rsx! {
                        span {
                            "data-testid": "knowledge-graph-chat-ticket",
                            class: "inline-block rounded bg-surface-control px-[3px] align-baseline text-[11.5px] font-semibold text-fg-muted",
                            ..tip,
                            {label}
                        }
                    }
                }
            },
        }
    }
}

/// A link the agent wrote. It opens in the default browser.
///
/// The original writes a `node="[object Object]"` attribute on it, which means nothing. It is left out.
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

/// Each property that `markdown_nodes` sets, but for an address, and its attribute.
const ATTRIBUTES: [(&str, &str); 11] = [
    ("ariaDescribedBy", "aria-describedby"),
    ("ariaLabel", "aria-label"),
    ("checked", "checked"),
    ("className", "class"),
    ("dataFootnoteBackref", "data-footnote-backref"),
    ("dataFootnoteRef", "data-footnote-ref"),
    ("dataFootnotes", "data-footnotes"),
    ("disabled", "disabled"),
    ("id", "id"),
    ("start", "start"),
    ("title", "title"),
];

/// The attributes of an element, sorted as Dioxus needs them.
fn attributes(element: &MarkdownElement) -> Vec<Attribute> {
    let mut attributes = Vec::new();
    if let Some(side) = text(element, "align") {
        attributes.push(Attribute::new("text-align", side, Some("style"), false));
    }
    if element.tag_name == "input" {
        attributes.push(Attribute::new("type", "checkbox", None, false));
    }
    for (property, name) in ATTRIBUTES {
        let value = match element.properties.get(property) {
            Some(PropertyValue::Flag(is_set)) if matches!(name, "checked" | "disabled") => {
                AttributeValue::Bool(*is_set)
            }
            Some(_) => AttributeValue::Text(text(element, property).unwrap_or_default()),
            None => continue,
        };
        attributes.push(Attribute::new(name, value, None, false));
    }
    attributes.sort_by_key(|attribute| attribute.name);
    attributes
}

fn text(element: &MarkdownElement, property: &str) -> Option<String> {
    let shown = |item: &ListItem| match item {
        ListItem::Number(number) => number.to_string(),
        ListItem::Text(text) => text.clone(),
    };
    Some(match element.properties.get(property)? {
        PropertyValue::Flag(flag) => flag.to_string(),
        PropertyValue::Number(number) => number.to_string(),
        PropertyValue::Text(text) => text.clone(),
        PropertyValue::List(items) => items.iter().map(shown).collect::<Vec<_>>().join(" "),
    })
}
