//! The page of `fixtures/record/fake-page.ts`, from the same data. It has to do what that one does.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_utils_board::page::{Element, GuestView, Page, Rect, StyledElement, ViewportSize};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::fakes::failure;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Node {
    pub id: String,
    tag: String,
    parent: Option<String>,
    matches: Vec<String>,
    classes: Vec<String>,
    r#type: String,
    disabled: bool,
    read_only: bool,
    editable: bool,
    value: String,
    #[serde(deserialize_with = "present")]
    selection: Option<Option<(usize, usize)>>,
    rect: [f64; 4],
    connected: Option<bool>,
    svg: bool,
    #[serde(deserialize_with = "present")]
    zoom: Option<Option<f64>>,
    #[serde(deserialize_with = "present")]
    answer: Option<Value>,
    attributes: BTreeMap<String, String>,
    styles: BTreeMap<String, String>,
    offset: (f64, f64),
    padding_top: String,
}

/// Whether an element has the attributes a selector names, such as `[a][b="c"], [d]`.
fn has_attributes(attributes: &BTreeMap<String, String>, selector: &str) -> bool {
    selector.split(", ").any(|part| {
        let Some(part) = part
            .strip_prefix('[')
            .and_then(|part| part.strip_suffix(']'))
        else {
            return false;
        };
        part.split("][").all(|wanted| match wanted.split_once('=') {
            None => attributes.contains_key(wanted),
            Some((name, value)) => {
                let own = attributes
                    .get(name)
                    .map(|own| format!("\"{}\"", escape(own)));
                own.as_deref() == Some(value)
            }
        })
    })
}

/// Stands in for the page's own escape, for the characters the cases use.
fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Tells `null` from a key that is not there.
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    value: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(value).map(Some)
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Data {
    nodes: Vec<Node>,
    active: Option<String>,
    viewport: Option<(f64, f64)>,
    no_selection: bool,
    refuses_text: bool,
}

#[derive(Debug)]
struct Shared {
    data: RefCell<Data>,
    log: RefCell<Vec<Value>>,
    copies: Cell<usize>,
}

#[derive(Debug, Clone)]
pub struct FakePage(Rc<Shared>);

#[derive(Debug, Clone)]
pub struct FakeElement {
    page: FakePage,
    index: usize,
}

impl PartialEq for FakeElement {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index
    }
}

impl FakePage {
    pub fn new(data: Value) -> Self {
        Self(Rc::new(Shared {
            data: RefCell::new(serde_json::from_value(data).unwrap()),
            log: RefCell::default(),
            copies: Cell::default(),
        }))
    }

    pub fn log(&self) -> Vec<Value> {
        self.0.log.borrow().clone()
    }

    pub fn take_log(&self) -> Vec<Value> {
        self.0.log.take()
    }

    /// Every element, as the recorder's fake page writes it down.
    pub fn dump(&self) -> Value {
        let elements = self.elements().map(|element| {
            let node = element.node();
            json!([
                node.id,
                node.parent,
                element.is_connected(),
                node.attributes.iter().collect::<Vec<_>>(),
                node.styles.iter().collect::<Vec<_>>(),
                node.classes
            ])
        });
        elements.collect()
    }

    pub fn note(&self, entry: Value) {
        self.0.log.borrow_mut().push(entry);
    }

    pub fn find(&self, id: Option<&str>) -> Option<FakeElement> {
        let id = id.filter(|id| !id.is_empty())?;
        let index = self
            .0
            .data
            .borrow()
            .nodes
            .iter()
            .position(|node| node.id == id);
        Some(FakeElement {
            page: self.clone(),
            index: index.unwrap(),
        })
    }

    pub fn set_active(&self, id: Option<&str>) {
        self.0.data.borrow_mut().active = id.map(str::to_owned);
    }

    pub fn change(&self, id: &str, change: impl FnOnce(&mut Node)) {
        let index = self.find(Some(id)).unwrap().index;
        change(&mut self.0.data.borrow_mut().nodes[index]);
    }

    /// The element leaves the page.
    pub fn disconnect(&self, id: &str) {
        self.change(id, |node| node.connected = Some(false));
    }

    fn elements(&self) -> impl DoubleEndedIterator<Item = FakeElement> {
        let count = self.0.data.borrow().nodes.len();
        let page = self.clone();
        (0..count).map(move |index| FakeElement {
            page: page.clone(),
            index,
        })
    }
}

impl FakeElement {
    pub fn id(&self) -> String {
        self.node().id
    }

    fn node(&self) -> Node {
        self.page.0.data.borrow().nodes[self.index].clone()
    }

    fn inside(&self, selector: &str) -> impl Iterator<Item = Self> {
        let child = selector.strip_prefix(":scope > ");
        let inside = self
            .page
            .elements()
            .filter(move |other| other != self && self.contains(other));
        inside.filter(move |other| match child {
            None => other.matches(selector),
            Some(child) => other.parent().as_ref() == Some(self) && other.matches(child),
        })
    }

    fn change(&self, change: impl FnOnce(&mut Node)) {
        change(&mut self.page.0.data.borrow_mut().nodes[self.index]);
    }
}

impl Element for FakeElement {
    fn tag_name(&self) -> String {
        self.node().tag
    }
    fn is_html(&self) -> bool {
        !self.node().svg
    }
    fn is_connected(&self) -> bool {
        self.node().connected.unwrap_or(true)
            && self.parent().is_none_or(|parent| parent.is_connected())
    }
    fn rect(&self) -> Rect {
        let [left, top, width, height] = self.node().rect;
        Rect::new(left, top, width, height)
    }
    fn client_width(&self) -> f64 {
        self.node().rect[2] - 10.0
    }
    fn offset_width(&self) -> f64 {
        self.node().rect[2]
    }
    fn parent(&self) -> Option<Self> {
        self.page.find(self.node().parent.as_deref())
    }
    fn has_class(&self, class: &str) -> bool {
        self.node().classes.iter().any(|own| own == class)
    }
    fn matches(&self, selector: &str) -> bool {
        let node = self.node();
        selector == "*"
            || node.matches.iter().any(|own| own == selector)
            || has_attributes(&node.attributes, selector)
    }
    fn closest(&self, selector: &str) -> Option<Self> {
        if self.matches(selector) {
            Some(self.clone())
        } else {
            self.parent()?.closest(selector)
        }
    }
    fn contains(&self, other: &Self) -> bool {
        self == other || other.parent().is_some_and(|parent| self.contains(&parent))
    }
    fn query(&self, selector: &str) -> Option<Self> {
        self.inside(selector).next()
    }
    fn count(&self, selector: &str) -> usize {
        self.inside(selector).count()
    }
    fn focus(&self) {
        self.page.set_active(Some(&self.id()));
        self.page.note(json!(["focus", self.id()]));
    }
    fn input_type(&self) -> String {
        self.node().r#type
    }
    fn is_disabled(&self) -> bool {
        self.node().disabled
    }
    fn is_read_only(&self) -> bool {
        self.node().read_only
    }
    fn is_content_editable(&self) -> bool {
        self.node().editable
    }
    fn value(&self) -> String {
        self.node().value
    }
    fn set_value(&self, value: &str) {
        self.page.note(json!(["value", self.id(), value]));
        self.page
            .change(&self.id(), |node| value.clone_into(&mut node.value));
    }
    fn selection(&self) -> Option<(usize, usize)> {
        self.node().selection.unwrap_or(Some((0, 0)))
    }
    fn set_cursor(&self, place: usize) {
        if self.selection().is_some() {
            self.page.note(json!(["cursor", self.id(), place, place]));
            self.page.change(&self.id(), |node| {
                node.selection = Some(Some((place, place)))
            });
        }
    }
    fn dispatch_input(&self) {
        self.page.note(json!(["input", self.id()]));
    }
    fn dispatch_enter(&self) {
        self.page.note(json!(["enter", self.id()]));
    }
}

impl StyledElement for FakeElement {
    fn attribute(&self, name: &str) -> Option<String> {
        self.node().attributes.get(name).cloned()
    }
    fn set_attribute(&self, name: &str, value: &str) {
        self.page.note(json!(["set", self.id(), name, value]));
        self.change(|node| drop(node.attributes.insert(name.into(), value.into())));
    }
    fn remove_attribute(&self, name: &str) {
        if self.attribute(name).is_some() {
            self.page.note(json!(["unset", self.id(), name]));
            self.change(|node| drop(node.attributes.remove(name)));
        }
    }
    fn style(&self, name: &str) -> String {
        self.node().styles.get(name).cloned().unwrap_or_default()
    }
    fn set_style(&self, name: &str, value: &str) {
        self.page.note(json!(["style", self.id(), name, value]));
        self.change(|node| drop(node.styles.insert(name.into(), value.into())));
    }
    fn remove_style(&self, name: &str) {
        if self.node().styles.contains_key(name) {
            self.page.note(json!(["unstyle", self.id(), name]));
            self.change(|node| drop(node.styles.remove(name)));
        }
    }
    fn remove_class(&self, class: &str) {
        self.page.note(json!(["class", self.id(), class]));
        self.change(|node| node.classes.retain(|own| own != class));
    }
    fn query_all(&self, selector: &str) -> Vec<Self> {
        self.inside(selector).collect()
    }
    fn deep_copy(&self) -> Self {
        let copies = self.page.0.copies.get() + 1;
        self.page.0.copies.set(copies);
        let originals = std::iter::once(self.clone()).chain(self.query_all("*"));
        let nodes = originals.map(|element| {
            let mut node = element.node();
            node.id = format!("{}~{copies}", node.id);
            if element == *self {
                node.connected = Some(false);
                node.parent = None;
            } else {
                node.parent = node.parent.map(|parent| format!("{parent}~{copies}"));
            }
            node
        });
        let nodes: Vec<Node> = nodes.collect();
        self.page.0.data.borrow_mut().nodes.extend(nodes);
        self.page
            .find(Some(&format!("{}~{copies}", self.id())))
            .unwrap()
    }
    fn replace_children(&self, children: &[Self]) {
        for child in self
            .page
            .elements()
            .filter(|child| child.parent().as_ref() == Some(self))
        {
            child.change(|node| {
                node.parent = None;
                node.connected = Some(false);
            });
        }
        let id = self.id();
        for child in children {
            child.change(|node| {
                node.parent = Some(id.clone());
                node.connected = Some(true);
            });
        }
        let ids: Vec<String> = children.iter().map(Self::id).collect();
        self.page.note(json!(["children", self.id(), ids]));
    }
    fn offset_top(&self) -> f64 {
        self.node().offset.0
    }
    fn offset_height(&self) -> f64 {
        self.node().offset.1
    }
    fn padding_top(&self) -> f64 {
        self.node()
            .padding_top
            .trim_end_matches("px")
            .parse()
            .unwrap_or(0.0)
    }
}

impl GuestView for FakeElement {
    fn run_script(&self, script: &str) -> LocalBoxFuture<'static, Result<Value, CaughtError>> {
        self.page.note(json!(["script", self.id(), script]));
        ready(
            self.node()
                .answer
                .ok_or_else(|| failure("the guest is gone")),
        )
        .boxed_local()
    }
    fn zoom_factor(&self) -> Option<f64> {
        self.node().zoom.unwrap_or(Some(1.0))
    }
}

impl Page for FakePage {
    type Element = FakeElement;

    fn active_element(&self) -> Option<FakeElement> {
        self.find(self.0.data.borrow().active.as_deref())
    }
    fn is_body(&self, element: &FakeElement) -> bool {
        element.tag_name() == "BODY"
    }
    fn contains(&self, element: &FakeElement) -> bool {
        element.is_connected()
    }
    fn query(&self, selector: &str) -> Option<FakeElement> {
        self.elements()
            .find(|element| element.is_connected() && element.matches(selector))
    }
    fn query_all(&self, selector: &str) -> Vec<FakeElement> {
        let found = self
            .elements()
            .filter(|element| element.is_connected() && element.matches(selector));
        found.collect()
    }
    fn escape_selector(&self, text: &str) -> String {
        escape(text)
    }
    fn element_from_point(&self, x: f64, y: f64) -> Option<FakeElement> {
        self.elements().rev().find(|element| {
            let rect = element.rect();
            element.is_connected()
                && x >= rect.left
                && x < rect.right
                && y >= rect.top
                && y < rect.bottom
        })
    }
    fn viewport(&self) -> ViewportSize {
        let (width, height) = self.0.data.borrow().viewport.unwrap_or((1000.0, 800.0));
        ViewportSize { width, height }
    }
    fn has_selection(&self) -> bool {
        !self.0.data.borrow().no_selection
    }
    fn extend_selection_backward(&self) {
        self.note(json!(["extend"]));
    }
    fn delete_selection(&self) {
        self.note(json!(["delete"]));
    }
    fn insert_text(&self, text: &str) -> bool {
        self.note(json!(["insert", text]));
        !self.0.data.borrow().refuses_text
    }
}
