//! The last changes of the page's elements, for `GET /mutations`.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use js_sys::Array;
use kangentic_ui_common::page;
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;
use web_sys::{Document, Element, MutationObserver, MutationObserverInit, MutationRecord, Node};

const RING_SIZE: usize = 1000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MutationEntry {
    pub ts: f64,
    pub target: String,
    /// `MutationRecord.type`
    pub kind: String,
    pub added_nodes: u32,
    pub removed_nodes: u32,
    pub attribute_name: Option<String>,
}

/// The newest 1,000 changes.
#[derive(Debug, Default)]
pub struct MutationRing(VecDeque<MutationEntry>);

impl MutationRing {
    pub fn push(&mut self, entry: MutationEntry) {
        self.0.push_back(entry);
        if self.0.len() > RING_SIZE {
            self.0.pop_front();
        }
    }

    /// The changes of the last `since_ms` milliseconds. None for a number that is none.
    #[must_use]
    pub fn since(&self, since_ms: f64, now: f64) -> Vec<&MutationEntry> {
        // `Math.max(0, NaN)` is `NaN`, and nothing is later than that.
        let window = if since_ms < 0.0 { 0.0 } else { since_ms };
        let cutoff = now - window;
        self.0.iter().filter(|entry| entry.ts >= cutoff).collect()
    }
}

/// What the observer is told to watch: `MutationObserverInit`
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
#[expect(clippy::struct_excessive_bools, reason = "the browser's own switches")]
pub struct Watched {
    pub child_list: bool,
    pub subtree: bool,
    pub attributes: bool,
    pub character_data: bool,
}

pub const WATCHED: Watched = Watched {
    child_list: true,
    subtree: true,
    attributes: true,
    character_data: false,
};

/// How an entry names a node that is no element: `#text` for a text.
#[must_use]
pub fn describe_other_node(node_name: &str) -> String {
    node_name.to_lowercase()
}

/// How an entry names an element. `tag` is `tagName`.
#[must_use]
pub fn describe_element(id: &str, test_id: Option<&str>, tag: &str) -> String {
    if !id.is_empty() {
        return format!("#{id}");
    }
    match test_id.filter(|test_id| !test_id.is_empty()) {
        Some(test_id) => format!("[data-testid=\"{test_id}\"]"),
        None => tag.to_lowercase(),
    }
}

fn describe_node(node: &Node) -> String {
    if let Some(element) = node.dyn_ref::<Element>() {
        let test_id = element.get_attribute("data-testid");
        return describe_element(&element.id(), test_id.as_deref(), &element.tag_name());
    }
    describe_other_node(&node.node_name())
}

fn read(record: &MutationRecord, ts: f64) -> MutationEntry {
    MutationEntry {
        ts,
        target: record
            .target()
            .map(|node| describe_node(&node))
            .unwrap_or_default(),
        kind: record.type_(),
        added_nodes: record.added_nodes().length(),
        removed_nodes: record.removed_nodes().length(),
        attribute_name: record.attribute_name(),
    }
}

/// Watches the page for as long as it lives.
fn watch(document: &Document, ring: Rc<RefCell<MutationRing>>) {
    let Some(body) = document.body() else { return };
    let changed = Closure::<dyn FnMut(Array)>::new(move |records: Array| {
        let ts = js_sys::Date::now();
        let mut ring = ring.borrow_mut();
        for record in records.iter() {
            ring.push(read(record.unchecked_ref(), ts));
        }
    });
    let Ok(observer) = MutationObserver::new(changed.as_ref().unchecked_ref()) else {
        return;
    };
    let what = MutationObserverInit::new();
    what.set_child_list(WATCHED.child_list);
    what.set_subtree(WATCHED.subtree);
    what.set_attributes(WATCHED.attributes);
    what.set_character_data(WATCHED.character_data);
    // Fails only when it is told to watch nothing.
    let _ = observer.observe_with_options(&body, &what);
    changed.forget();
}

/// `installMutationObserver()`: starts once the page has a body, and answers what changed.
#[must_use]
pub fn install_mutation_observer() -> Rc<RefCell<MutationRing>> {
    let ring = Rc::<RefCell<MutationRing>>::default();
    let Some(document) = page::document() else {
        return ring;
    };
    if document.ready_state() != "loading" {
        watch(&document, Rc::clone(&ring));
        return ring;
    }
    let (page, changes) = (document.clone(), Rc::clone(&ring));
    let start = Closure::once_into_js(move || watch(&page, changes));
    // Fails only for a listener that is no function.
    let _ = document.add_event_listener_with_callback("DOMContentLoaded", start.unchecked_ref());
    ring
}
