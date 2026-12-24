//! The page of `fixtures/record/fake-page.ts`, from the same data. It has to do what that one does.

use std::cell::RefCell;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use kangentic_ui_helpers_board::page::{Element, GuestView, Page, Rect, ViewportSize};
use serde::Deserialize;
use serde_json::{Value, json};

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
}

/// Tells `null` from a key that is not there.
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(value: D) -> Result<Option<T>, D::Error> {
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
        }))
    }

    pub fn log(&self) -> Vec<Value> {
        self.0.log.borrow().clone()
    }

    pub fn note(&self, entry: Value) {
        self.0.log.borrow_mut().push(entry);
    }

    pub fn find(&self, id: Option<&str>) -> Option<FakeElement> {
        let id = id.filter(|id| !id.is_empty())?;
        let index = self.0.data.borrow().nodes.iter().position(|node| node.id == id);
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
        self.page
            .elements()
            .filter(move |other| other != self && self.contains(other) && other.matches(selector))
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
        self.node().matches.iter().any(|own| own == selector)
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
            self.page
                .change(&self.id(), |node| node.selection = Some(Some((place, place))));
        }
    }
    fn dispatch_input(&self) {
        self.page.note(json!(["input", self.id()]));
    }
    fn dispatch_enter(&self) {
        self.page.note(json!(["enter", self.id()]));
    }
}

impl GuestView for FakeElement {
    fn run_script(&self, script: &str) -> LocalBoxFuture<'static, Result<Value, String>> {
        self.page.note(json!(["script", self.id(), script]));
        ready(self.node().answer.ok_or_else(|| "the guest is gone".to_owned())).boxed_local()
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
    fn element_from_point(&self, x: f64, y: f64) -> Option<FakeElement> {
        self.elements().rev().find(|element| {
            let rect = element.rect();
            element.is_connected() && x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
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
