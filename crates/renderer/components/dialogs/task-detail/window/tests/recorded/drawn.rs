//! What the components drew, line by line as `fixtures/record/draw.tsx` writes it, and what a person does to it.

use std::any::Any;
use std::rc::Rc;

use dioxus::core::{
    AttributeValue, DynamicNode, ElementId, TemplateAttribute, TemplateNode, VNode,
};
use dioxus::prelude::*;
use dioxus_html::{
    PlatformEventData, SerializedAnimationData, SerializedDragData, SerializedFormData,
    SerializedHtmlEventConverter, SerializedKeyboardData, SerializedMouseData, set_event_converter,
};
use serde_json::{Value, json};

/// An element, found by its test id, its label, a `data-` attribute, its tag as in `<button`, or a text of its own as in
/// `"Edit`.
struct Named {
    names: Vec<String>,
    /// The element around it, by its place in the list.
    parent: Option<usize>,
    /// What it listens to, such as `onclick`.
    listeners: Vec<(&'static str, ElementId)>,
}

/// The page as lines: a tag with its attributes by name, or a text.
#[derive(Default)]
pub struct Page {
    pub lines: Vec<String>,
    ends_in_text: bool,
    named: Vec<Named>,
    /// The element that is drawn now, by its place in `named`.
    inside: Option<usize>,
}

/// An attribute's value as the page has it, or `None` for one that is not there.
fn value_of(name: &str, value: &AttributeValue) -> Option<String> {
    match value {
        // On whatever its value is. React leaves it empty.
        AttributeValue::Text(_) if name == "inert" => Some(String::new()),
        AttributeValue::Text(text) => Some(text.clone()),
        AttributeValue::Float(number) => Some(number.to_string()),
        AttributeValue::Int(number) => Some(number.to_string()),
        AttributeValue::Bool(flag) if name.starts_with("aria-") || name.starts_with("data-") => {
            Some(flag.to_string())
        }
        AttributeValue::Bool(flag) => flag.then(String::new),
        AttributeValue::Listener(_) | AttributeValue::Any(_) | AttributeValue::None => None,
    }
}

impl Page {
    pub fn of(dom: &VirtualDom) -> Self {
        let mut page = Self::default();
        page.node(dom, dom.base_scope().root_node());
        page
    }

    /// What a portal draws stays in its place, as in `scripts/port-record.mjs`. `ui-common` moves it to the page's end.
    fn portal(&mut self, dom: &VirtualDom, node: &VNode) {
        let first = self.lines.len();
        self.ends_in_text = false;
        self.node(dom, node);
        // The element `AtPageEnd` has around a dialog, which has no box of its own.
        if self
            .lines
            .get(first)
            .is_some_and(|line| line == "<div | class=contents")
        {
            self.lines.remove(first);
            self.lines.pop();
        }
    }

    fn node(&mut self, dom: &VirtualDom, node: &VNode) {
        for root in node.template.roots {
            self.template(dom, node, root);
        }
    }

    fn text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(inside) = self.inside {
            self.named[inside].names.push(format!("\"{text}"));
        }
        match self.lines.last_mut().filter(|_| self.ends_in_text) {
            Some(line) => line.push_str(text),
            None => self.lines.push(format!("\"{text}")),
        }
        self.ends_in_text = true;
    }

    fn template(&mut self, dom: &VirtualDom, node: &VNode, template: &TemplateNode) {
        match template {
            TemplateNode::Text { text } => self.text(text),
            TemplateNode::Dynamic { id } => match &node.dynamic_nodes[*id] {
                DynamicNode::Component(component) => {
                    let scope = component.mounted_scope(*id, node, dom).unwrap();
                    if component.name.ends_with("::Portal") {
                        self.portal(dom, scope.root_node());
                    } else {
                        self.node(dom, scope.root_node());
                    }
                }
                DynamicNode::Text(text) => self.text(&text.value),
                DynamicNode::Fragment(nodes) => {
                    for node in nodes {
                        self.node(dom, node);
                    }
                }
                DynamicNode::Placeholder(_) => {}
            },
            TemplateNode::Element {
                tag,
                attrs,
                children,
                ..
            } => self.element(dom, node, (tag, attrs, children)),
        }
    }

    fn element(
        &mut self,
        dom: &VirtualDom,
        node: &VNode,
        (tag, attrs, children): (&str, &[TemplateAttribute], &[TemplateNode]),
    ) {
        let mut attributes: Vec<(String, String)> = Vec::new();
        let mut styles: Vec<String> = Vec::new();
        let mut listeners = Vec::new();
        let mut add = |name: &str, namespace: Option<&str>, value: String| {
            if namespace == Some("style") {
                styles.push(format!("{name}:{value}"));
            } else if name == "style" {
                styles.push(value.trim_end_matches(';').to_owned());
            } else if name == "class" {
                let classes: Vec<&str> = value.split_whitespace().collect();
                attributes.push((name.to_owned(), classes.join(" ")));
            } else if name != "dangerous_inner_html" {
                // Those are the lines of an icon.
                attributes.push((name.to_lowercase(), value));
            }
        };
        for attribute in attrs {
            match attribute {
                TemplateAttribute::Static {
                    name,
                    value,
                    namespace,
                } => add(name, *namespace, (*value).to_owned()),
                TemplateAttribute::Dynamic { id } => {
                    for attribute in &*node.dynamic_attrs[*id] {
                        if matches!(attribute.value, AttributeValue::Listener(_)) {
                            let element = node.mounted_dynamic_attribute(*id, dom);
                            listeners.extend(element.map(|element| (attribute.name, element)));
                        }
                        if let Some(value) = value_of(attribute.name, &attribute.value) {
                            add(attribute.name, attribute.namespace, value);
                        }
                    }
                }
            }
        }
        if !styles.is_empty() {
            attributes.push(("style".to_owned(), styles.join(";")));
        }
        let mut names = vec![format!("<{tag}")];
        for (name, value) in &attributes {
            if name == "data-testid" || name == "aria-label" {
                names.push(value.clone());
            }
            if name.starts_with("data-") {
                names.push(name.clone());
            }
        }
        let around = self.inside.replace(self.named.len());
        self.named.push(Named {
            names,
            parent: around,
            listeners,
        });
        let mut written: Vec<String> = attributes
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        written.sort_unstable();
        written.insert(0, format!("<{tag}"));
        self.lines.push(written.join(" | "));
        self.ends_in_text = false;
        // What is in a field is its `value`.
        if !["svg", "input", "textarea"].contains(&tag) {
            for child in children {
                self.template(dom, node, child);
            }
        }
        self.lines.push(format!("</{tag}"));
        self.ends_in_text = false;
        self.inside = around;
    }
}

/// Sends an event to an element with this name, and to what is around it. `at` says which of several.
pub fn tell<Data: Any>(
    dom: &VirtualDom,
    event: &str,
    (name, at): (&str, u64),
    data: Data,
) -> Event<dyn Any> {
    let page = Page::of(dom);
    let mut named = page
        .named
        .iter()
        .filter(|one| one.names.iter().any(|known| known == name));
    let target = named.nth(usize::try_from(at).unwrap());
    // The first that listens. The event goes on from there by itself.
    let around = |one: &&Named| one.parent.map(|parent| &page.named[parent]);
    let element = std::iter::successors(target, around).find_map(|one| {
        let mut listeners = one.listeners.iter();
        listeners.find(|(listens, _)| listens.strip_prefix("on") == Some(event))
    });
    let (_, element) = element
        .ok_or_else(|| format!("nothing with a {event} is called {name}"))
        .unwrap();
    set_event_converter(Box::new(SerializedHtmlEventConverter));
    let data = PlatformEventData::new(Box::new(data));
    let data = Event::new(Rc::new(data) as Rc<dyn Any>, event != "mouseenter");
    dom.runtime().handle_event(event, data.clone(), *element);
    data
}

/// Presses the button of the mouse on an element.
pub fn press(dom: &VirtualDom, name: &str) {
    tell(dom, "mousedown", (name, 0), SerializedMouseData::default());
}

/// Moves the mouse over an element.
pub fn enter(dom: &VirtualDom, name: &str, at: u64) {
    tell(
        dom,
        "mouseenter",
        (name, at),
        SerializedMouseData::default(),
    );
}

/// Drags a file `over` an element, lets it `leave` or `drop`. No file comes with it: only a browser has one.
pub fn drag(dom: &VirtualDom, name: &str, does: &str) {
    let event = match does {
        "over" => "dragover",
        "leave" => "dragleave",
        "drop" => "drop",
        other => unreachable!("{other}"),
    };
    let data = json!({
        "mouse": SerializedMouseData::default(),
        "data_transfer": { "items": [], "files": [], "effect_allowed": "all", "drop_effect": "copy" },
    });
    let data: SerializedDragData = serde_json::from_value(data).unwrap();
    tell(dom, event, (name, 0), data);
}

/// Presses a key in an element. What comes back says what the page did to the event.
pub fn press_key(dom: &VirtualDom, name: &str, key: &str) -> Vec<&'static str> {
    press_key_held(dom, name, key, false)
}

/// The same, with Shift held or not.
pub fn press_key_held(
    dom: &VirtualDom,
    name: &str,
    key: &str,
    with_shift: bool,
) -> Vec<&'static str> {
    let data = json!({
        "char_code": 0, "is_composing": false, "key": key, "key_code": 0, "code": "Unidentified", "alt_key": false,
        "ctrl_key": false, "meta_key": false, "shift_key": with_shift, "location": 0, "repeat": false, "which": 0,
    });
    let data: SerializedKeyboardData = serde_json::from_value(data).unwrap();
    let event = tell(dom, "keydown", (name, 0), data);
    let did = [
        (!event.default_action_enabled(), "prevented"),
        (!event.propagates(), "stopped"),
    ];
    did.into_iter()
        .filter(|(is_so, _)| *is_so)
        .map(|(_, did)| did)
        .collect()
}

/// Leaves a field with this text.
pub fn type_text(dom: &VirtualDom, name: &str, text: &str) {
    let data = SerializedFormData::new(text.to_owned(), Vec::new());
    tell(dom, "input", (name, 0), data);
}

/// Ends the animation of an element.
pub fn end_animation(dom: &VirtualDom, name: &str) {
    let data = json!({ "animation_name": "", "pseudo_element": "", "elapsed_time": 0.0 });
    let data: SerializedAnimationData = serde_json::from_value(data).unwrap();
    tell(dom, "animationend", (name, 0), data);
}

/// Clicks an element. `options` says which of several, and what keys are held.
pub fn click(dom: &VirtualDom, name: &str, options: Option<&Value>) {
    let option = |key: &str| options.and_then(|options| options.get(key));
    let at = option("at").and_then(Value::as_u64).unwrap_or_default();
    let mut data = serde_json::to_value(SerializedMouseData::default()).unwrap();
    for (held, key) in [("shift_key", "shiftKey"), ("ctrl_key", "ctrlKey")] {
        data[held] = json!(option(key).is_some_and(|held| held == true));
    }
    let data: SerializedMouseData = serde_json::from_value(data).unwrap();
    tell(dom, "click", (name, at), data);
}

/// The page after a step, from the page before it and the recorder's line about what changed.
pub fn changed(page: &mut Vec<String>, line: &[Value]) {
    let count = |index: usize| usize::try_from(line[index].as_u64().unwrap()).unwrap();
    let lines: Vec<String> = serde_json::from_value(line[3].clone()).unwrap();
    let from = count(1);
    page.splice(from..from + count(2), lines);
}

/// The first line that differs, and what stands before it.
pub fn difference(port: &[String], original: &[String]) -> Option<String> {
    if port == original {
        return None;
    }
    let same = port
        .iter()
        .zip(original)
        .take_while(|(left, right)| left == right)
        .count();
    let around = |lines: &[String], from: usize, to: usize| {
        lines[from.min(lines.len())..to.min(lines.len())].join("\n    ")
    };
    Some(format!(
        "line {same} differs, after\n    {}\n  the original has\n    {}\n  the port has\n    {}",
        around(original, same.saturating_sub(4), same),
        around(original, same, same + 4),
        around(port, same, same + 4),
    ))
}
