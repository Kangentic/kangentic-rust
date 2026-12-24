//! Goes through each dialog that connects a tracker as `examples/original/walk.ts` went through the original's, and
//! compares what it draws, asks, tells and reports after every step. The focus is compared in a browser.
//!
//! `fixtures/walks.json` is what the original did. To make it again, serve the original as
//! `examples/original/main.tsx` says, open it with `?page=walks`, and save what this answers there:
//!
//! ```js
//! const { record } = await import('/crates/ui-backlog/examples/original/walk.ts');
//! JSON.stringify({ cases: await record() })
//! ```

#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a case that does not read as expected fails its test"
)]

use std::any::Any;
use std::collections::HashSet;
use std::future::Future;
use std::rc::Rc;
use std::task::{Context, Waker};

use dioxus::core::{AttributeValue, DynamicNode, ElementId, NoOpMutations, TemplateAttribute, TemplateNode};
use dioxus::prelude::*;
use dioxus_html::input_data::keyboard_types::{Code, Key, Location, Modifiers};
use dioxus_html::{
    PlatformEventData, SerializedFocusData, SerializedFormData, SerializedHtmlEventConverter,
    SerializedKeyboardData, SerializedMouseData, set_event_converter,
};
use kangentic_core_link::Failure;
use serde::Deserialize;
use serde_json::Value;

use crate::stage::{HeldCore, Stage, Walk};

mod drawn;
#[path = "../examples/pages/stage.rs"]
mod stage;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Step {
    Click(String),
    Type(String, String),
    Key(String, String),
    Blur(String),
    Answer(String, Value),
    Refuse(String, String),
    Remove(bool),
}

#[derive(Deserialize)]
struct Steps {
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Seen {
    heard: Vec<Value>,
    markup: Vec<usize>,
}

#[derive(Deserialize)]
struct Recorded {
    pieces: Vec<String>,
    steps: Vec<Seen>,
}

#[derive(Deserialize)]
struct Case {
    input: (Value,),
    output: Recorded,
}

#[derive(Deserialize)]
struct Recording {
    cases: Vec<Case>,
}

#[derive(Clone, Copy)]
struct Found {
    element: ElementId,
    is_disabled: bool,
}

struct Page {
    dom: VirtualDom,
    core: HeldCore,
}

impl Page {
    fn new(walk: Walk) -> Self {
        set_event_converter(Box::new(SerializedHtmlEventConverter));
        let core = HeldCore::default();
        let mut dom = VirtualDom::new(Stage).with_root_context(core.clone());
        dom.rebuild_in_place();
        let mut page = Self { dom, core };
        page.show(Some(walk));
        page
    }

    fn show(&mut self, walk: Option<Walk>) {
        self.dom.in_scope(ScopeId::ROOT, || stage::show(&self.core, walk));
        self.settle();
    }

    fn settle(&mut self) {
        let mut context = Context::from_waker(Waker::noop());
        while std::pin::pin!(self.dom.wait_for_work())
            .poll(&mut context)
            .is_ready()
        {
            self.dom.render_immediate(&mut NoOpMutations);
        }
    }

    /// Sends it to the element of this test id. Nothing happens where there is none, which the next look shows.
    fn send<Data: 'static>(&self, name: &str, data: Data, bubbles: bool, test_id: &str) {
        let Some(found) = find(&self.dom, self.dom.base_scope().root_node(), test_id) else {
            return;
        };
        // A browser clicks no disabled button.
        if name == "click" && found.is_disabled {
            return;
        }
        let data = Rc::new(PlatformEventData::new(Box::new(data))) as Rc<dyn Any>;
        let event = Event::new(data, bubbles);
        self.dom.runtime().handle_event(name, event, found.element);
    }

    fn act(&mut self, step: Step) {
        match step {
            Step::Click(test_id) => self.send("click", SerializedMouseData::default(), true, &test_id),
            Step::Type(test_id, text) => {
                let data = SerializedFormData::new(text, Vec::new());
                self.send("input", data, true, &test_id);
            }
            Step::Key(test_id, key) => {
                let key = key.parse::<Key>().expect("a key");
                let data = SerializedKeyboardData::new(
                    key,
                    Code::Unidentified,
                    Location::Standard,
                    false,
                    Modifiers::empty(),
                    false,
                );
                self.send("keydown", data, true, &test_id);
            }
            Step::Blur(test_id) => {
                let data = SerializedFocusData::default();
                self.send("focusout", data, true, &test_id);
            }
            Step::Answer(channel, value) => self.core.answer(&channel, Ok(value)),
            Step::Refuse(channel, message) => {
                self.core.answer(&channel, Err(Failure::new("Error", message)));
            }
            Step::Remove(is_gone) => {
                assert!(is_gone, "there is no other way");
                self.show(None);
            }
        }
        self.settle();
    }

    /// What stands on the stage, then the popovers, then the dialogs.
    fn markup(&self) -> Vec<String> {
        let mut markup = dioxus_ssr::render(&self.dom);
        // On a layer that is still fading in, which ends by the clock and not by a step.
        for fade in ["overlay-backdrop-in", "overlay-content-in", "overlay-popover-in"] {
            markup = markup.replace(fade, "");
        }
        let mut pieces = drawn::drawn(&markup);
        pieces.remove(0);
        pieces.pop();
        drawn::by_layer(pieces)
    }
}

fn find(dom: &VirtualDom, node: &VNode, test_id: &str) -> Option<Found> {
    let mut roots = node.template.roots.iter();
    roots.find_map(|root| find_in_template(dom, node, root, test_id))
}

fn find_in_template(dom: &VirtualDom, node: &VNode, template: &TemplateNode, test_id: &str) -> Option<Found> {
    match template {
        TemplateNode::Text { .. } => None,
        TemplateNode::Dynamic { id } => match &node.dynamic_nodes[*id] {
            DynamicNode::Component(component) => {
                let scope = component.mounted_scope(*id, node, dom)?;
                find(dom, scope.root_node(), test_id)
            }
            DynamicNode::Fragment(nodes) => nodes.iter().find_map(|node| find(dom, node, test_id)),
            DynamicNode::Text(_) | DynamicNode::Placeholder(_) => None,
        },
        TemplateNode::Element { attrs, children, .. } => {
            let mut is_it = false;
            let mut is_disabled = false;
            let mut element = None;
            for attribute in *attrs {
                match attribute {
                    TemplateAttribute::Static { name, value, .. } => {
                        is_it |= *name == "data-testid" && *value == test_id;
                    }
                    TemplateAttribute::Dynamic { id } => {
                        element = element.or_else(|| node.mounted_dynamic_attribute(*id, dom));
                        for attribute in node.dynamic_attrs[*id].iter() {
                            match (&attribute.value, attribute.name) {
                                (AttributeValue::Text(text), "data-testid") => is_it |= text == test_id,
                                (AttributeValue::Bool(is_set), "disabled") => is_disabled = *is_set,
                                _ => {}
                            }
                        }
                    }
                }
            }
            if is_it {
                let element = element.unwrap_or_else(|| panic!("{test_id} listens to nothing"));
                return Some(Found { element, is_disabled });
            }
            let mut children = children.iter();
            children.find_map(|child| find_in_template(dom, node, child, test_id))
        }
    }
}

/// The first few differences, each with its place.
fn differences(expected: &[&str], found: &[String]) -> Vec<String> {
    let longest = expected.len().max(found.len());
    let differ =
        (0..longest).filter(|&index| expected.get(index).copied() != found.get(index).map(String::as_str));
    let shown = differ.take(4).map(|index| {
        format!(
            "    {index}: original {:?}\n        port     {:?}",
            expected.get(index),
            found.get(index)
        )
    });
    shown.collect()
}

#[test]
fn a_dialog_goes_the_way_the_original_goes() {
    let recording: Recording =
        serde_json::from_str(include_str!("../fixtures/walks.json")).expect("a recording");
    let mut problems = Vec::new();
    let mut names = HashSet::new();
    for Case {
        input: (walk,),
        output,
    } in recording.cases
    {
        let Steps { steps } = Steps::deserialize(&walk).expect("steps");
        let walk = Walk::deserialize(&walk).expect("a walk");
        let name = walk.name.clone();
        assert_eq!(
            output.steps.len(),
            steps.len() + 1,
            "{name}: one look before the first step"
        );
        let mut page = Page::new(walk);
        let mut steps = steps.into_iter();
        for (index, expected) in output.steps.iter().enumerate() {
            let mut action = "at first".to_owned();
            if index > 0 {
                let step = steps.next().expect("as many steps");
                action = format!("{step:?}");
                page.act(step);
            }
            let heard = page.core.heard();
            if heard != expected.heard {
                let (original, port) = (Value::from(expected.heard.clone()), Value::from(heard));
                problems.push(format!(
                    "{name} {index} {action}\n    original {original}\n    port     {port}"
                ));
            }
            let markup: Vec<_> = expected
                .markup
                .iter()
                .map(|&place| output.pieces[place].as_str())
                .collect();
            let differ = differences(&markup, &page.markup());
            if !differ.is_empty() {
                problems.push(format!("{name} {index} {action}\n{}", differ.join("\n")));
            }
        }
        assert!(names.insert(name), "two walks have one name");
    }
    assert!(
        problems.is_empty(),
        "{} steps differ:\n{}",
        problems.len(),
        problems.join("\n")
    );
}
