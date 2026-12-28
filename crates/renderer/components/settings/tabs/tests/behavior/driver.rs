//! One tab of the settings that a test clicks and types in, over a main process that says what the test tells it to.
#![allow(dead_code, reason = "the tests of a tab use a part of it")]

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Waker};

use dioxus::core::{
    AttributeValue, DynamicNode, ElementId, NoOpMutations, TemplateAttribute, TemplateNode,
};
use dioxus::prelude::*;
use dioxus_html::input_data::keyboard_types::{Code, Key, Location, Modifiers};
use dioxus_html::{
    PlatformEventData, SerializedFocusData, SerializedFormData, SerializedHtmlEventConverter,
    SerializedKeyboardData, SerializedMouseData, set_event_converter,
};
use serde_json::{Value, json};

use super::desk::Answers;
use super::shown_tabs::{OneTab, ShownTabs};

/// The time in every test: 2026-11-02T09:05:00.000Z.
const NOW: i64 = 1_793_610_300_000;

type Shown = Rc<RefCell<Option<ShownTabs>>>;
type Closed = Rc<Cell<Option<Signal<bool>>>>;
type Search = Rc<Cell<Option<Signal<String>>>>;

#[derive(Clone, Props)]
struct RootProps {
    tab: String,
    state: Value,
    answers: Answers,
    shown: Shown,
    closed: Closed,
    search: Search,
}

impl PartialEq for RootProps {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[expect(non_snake_case, reason = "a component")]
fn Root(props: RootProps) -> Element {
    let RootProps {
        tab,
        state,
        answers,
        shown,
        closed,
        search,
    } = props;
    let is_closed = use_signal(|| false);
    closed.set(Some(is_closed));
    let searched = use_signal(String::new);
    search.set(Some(searched));
    let tabs = use_hook(|| ShownTabs::new(&state, answers, Rc::new(|| NOW)));
    tabs.provide();
    shown.replace(Some(tabs));
    rsx! {
        if !is_closed() {
            OneTab { tab, state, search: searched() }
        }
    }
}

/// An element as a test sees it.
#[derive(Debug, Clone)]
pub struct Seen {
    tag: &'static str,
    attributes: Vec<(String, String)>,
    pub text: String,
    /// Itself, or the nearest one around it that can listen.
    element: Option<ElementId>,
}

impl Seen {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        let found = self.attributes.iter().find(|(known, _)| known == name)?;
        Some(&found.1)
    }

    fn is(&self, name: &str) -> bool {
        match name.strip_prefix("text:") {
            Some(text) => self.tag == "button" && self.text == text,
            None => match name.split_once('=') {
                Some(("tag", tag)) => self.tag == tag,
                Some((attribute, value)) => self.attribute(attribute) == Some(value),
                None => self.attribute("data-testid") == Some(name),
            },
        }
    }

    pub fn is_disabled(&self) -> bool {
        self.attribute("disabled")
            .is_some_and(|value| value != "false")
    }
}

pub struct TabPage {
    dom: VirtualDom,
    shown: Shown,
    closed: Closed,
    search: Search,
}

impl TabPage {
    pub fn open(tab: &str, state: Value, answers: Value) -> Self {
        set_event_converter(Box::new(SerializedHtmlEventConverter));
        let (shown, closed, search) = (Shown::default(), Closed::default(), Search::default());
        let props = RootProps {
            tab: tab.to_owned(),
            state,
            answers: serde_json::from_value(answers).expect("answers"),
            shown: shown.clone(),
            closed: closed.clone(),
            search: search.clone(),
        };
        let mut dom = VirtualDom::new_with_props(Root, props);
        dom.rebuild_in_place();
        let mut page = Self {
            dom,
            shown,
            closed,
            search,
        };
        page.settle();
        page
    }

    pub fn tabs(&self) -> ShownTabs {
        self.shown.borrow().clone().expect("an app")
    }

    fn settle(&mut self) {
        let mut context = Context::from_waker(Waker::noop());
        while pin!(self.dom.wait_for_work()).poll(&mut context).is_ready() {
            self.dom.render_immediate(&mut NoOpMutations);
        }
    }

    /// The panel goes away.
    pub fn close(&mut self) {
        let mut closed = self.closed.get().expect("a page");
        self.inside(|_| closed.set(true));
    }

    /// The user looks for something in the panel.
    pub fn search(&mut self, query: &str) {
        let mut searched = self.search.get().expect("a page");
        self.inside(|_| searched.set(query.to_owned()));
    }

    /// Something of the app changes meanwhile.
    pub fn inside<Given>(&mut self, change: impl FnOnce(&ShownTabs) -> Given) -> Given {
        let tabs = self.tabs();
        let given = self.dom.in_scope(ScopeId::ROOT, || change(&tabs));
        self.settle();
        given
    }

    /// The elements in the order they stand in.
    pub fn elements(&self) -> Vec<Seen> {
        let mut found = Vec::new();
        collect(
            &self.dom,
            self.dom.base_scope().root_node(),
            None,
            &mut found,
        );
        found
    }

    /// By its `data-testid`, by the text of a button after `text:`, or by `attribute=value`. `@1` is the second.
    pub fn find(&self, name: &str) -> Option<Seen> {
        let (name, place) = name.rsplit_once('@').unwrap_or((name, "0"));
        let place = place.parse().expect("a place");
        self.elements()
            .into_iter()
            .filter(|element| element.is(name))
            .nth(place)
    }

    pub fn get(&self, name: &str) -> Seen {
        self.find(name)
            .unwrap_or_else(|| panic!("no {name} on the page"))
    }

    pub fn is_checked(&self, name: &str) -> bool {
        self.get(name).attribute("aria-checked") == Some("true")
    }

    /// Only the element itself hears it. A row asks the browser whether a click was on its switch, and there is none here.
    fn tell<Told: 'static>(&mut self, name: &str, event: &str, told: Told) {
        let element = self.get(name).element.expect("something that listens");
        let told = Rc::new(PlatformEventData::new(Box::new(told))) as Rc<dyn Any>;
        self.dom
            .runtime()
            .handle_event(event, Event::new(told, false), element);
        self.settle();
    }

    pub fn click(&mut self, name: &str) {
        // A browser clicks no disabled button.
        if !self.get(name).is_disabled() {
            self.tell(name, "click", SerializedMouseData::default());
        }
    }

    pub fn type_in(&mut self, name: &str, text: &str) {
        let told = SerializedFormData::new(text.to_owned(), Vec::new());
        self.tell(name, "input", told);
    }

    pub fn choose(&mut self, name: &str, value: &str) {
        let told = SerializedFormData::new(value.to_owned(), Vec::new());
        self.tell(name, "change", told);
    }

    pub fn enter(&mut self, name: &str) {
        self.tell(name, "focusin", SerializedFocusData::default());
    }

    pub fn leave(&mut self, name: &str) {
        // Some fields listen for the one and some for the other, and a browser sends both.
        self.tell(name, "blur", SerializedFocusData::default());
        self.tell(name, "focusout", SerializedFocusData::default());
    }

    pub fn press(&mut self, name: &str, key: &str) {
        let told = SerializedKeyboardData::new(
            key.parse::<Key>().expect("a key"),
            Code::Unidentified,
            Location::Standard,
            false,
            Modifiers::empty(),
            false,
        );
        self.tell(name, "keydown", told);
    }

    /// What was asked since the last look.
    pub fn asked(&self) -> Vec<Value> {
        self.tabs().main.heard()
    }

    /// The kind, the title and the body of each toast that shows.
    pub fn toasts(&self) -> Vec<Value> {
        let toasts = self.tabs().app.toasts.get();
        let toasts = toasts.toasts.iter();
        toasts
            .map(|toast| json!([toast.variant, toast.title, toast.message]))
            .collect()
    }
}

fn plain(value: &AttributeValue) -> Option<String> {
    match value {
        AttributeValue::Text(text) => Some(text.clone()),
        AttributeValue::Bool(is_set) => Some(is_set.to_string()),
        AttributeValue::Int(number) => Some(number.to_string()),
        AttributeValue::Float(number) => Some(number.to_string()),
        _ => None,
    }
}

/// Adds the elements of a node to `found`, and gives its text.
fn collect(
    dom: &VirtualDom,
    node: &VNode,
    around: Option<ElementId>,
    found: &mut Vec<Seen>,
) -> String {
    let roots = node.template.roots.iter();
    roots
        .map(|root| collect_template(dom, node, root, around, found))
        .collect()
}

fn collect_template(
    dom: &VirtualDom,
    node: &VNode,
    template: &TemplateNode,
    around: Option<ElementId>,
    found: &mut Vec<Seen>,
) -> String {
    match template {
        TemplateNode::Text { text } => (*text).to_owned(),
        TemplateNode::Dynamic { id } => match &node.dynamic_nodes[*id] {
            DynamicNode::Component(component) => {
                let scope = component.mounted_scope(*id, node, dom);
                scope.map_or_else(String::new, |scope| {
                    collect(dom, scope.root_node(), around, found)
                })
            }
            DynamicNode::Fragment(nodes) => {
                let nodes = nodes.iter();
                nodes
                    .map(|node| collect(dom, node, around, found))
                    .collect()
            }
            DynamicNode::Text(text) => text.value.clone(),
            DynamicNode::Placeholder(_) => String::new(),
        },
        TemplateNode::Element {
            tag,
            attrs,
            children,
            ..
        } => {
            let mut element = None;
            let mut attributes = Vec::new();
            for attribute in *attrs {
                match attribute {
                    TemplateAttribute::Static { name, value, .. } => {
                        attributes.push(((*name).to_owned(), (*value).to_owned()));
                    }
                    TemplateAttribute::Dynamic { id } => {
                        element = element.or_else(|| node.mounted_dynamic_attribute(*id, dom));
                        let given = node.dynamic_attrs[*id].iter();
                        attributes.extend(given.filter_map(|attribute| {
                            Some((attribute.name.to_owned(), plain(&attribute.value)?))
                        }));
                    }
                }
            }
            let element = element.or(around);
            let place = found.len();
            found.push(Seen {
                tag,
                attributes,
                text: String::new(),
                element,
            });
            let children = children.iter();
            let text: String = children
                .map(|child| collect_template(dom, node, child, element, found))
                .collect();
            found[place].text.clone_from(&text);
            text
        }
    }
}
