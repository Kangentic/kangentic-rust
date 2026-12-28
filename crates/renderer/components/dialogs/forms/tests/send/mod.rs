//! Tells one element of a page that is drawn without a browser of an event. The tests of `ui-sidebar` use it too.

use std::any::Any;
use std::rc::Rc;

use dioxus::core::{AttributeValue, DynamicNode, ElementId, TemplateAttribute, TemplateNode};
use dioxus::prelude::*;
use dioxus_html::{PlatformEventData, SerializedHtmlEventConverter, set_event_converter};

/// The first element with this attribute. It has to have a listener or another attribute that can change.
fn find(dom: &VirtualDom, node: &VNode, wanted: (&str, &str)) -> Option<ElementId> {
    let mut roots = node.template.roots.iter();
    roots.find_map(|root| find_in(dom, node, root, wanted))
}

fn find_in(
    dom: &VirtualDom,
    node: &VNode,
    template: &TemplateNode,
    wanted: (&str, &str),
) -> Option<ElementId> {
    match template {
        TemplateNode::Text { .. } => None,
        TemplateNode::Dynamic { id } => match &node.dynamic_nodes[*id] {
            DynamicNode::Component(component) => {
                let scope = component.mounted_scope(*id, node, dom)?;
                find(dom, scope.root_node(), wanted)
            }
            DynamicNode::Fragment(nodes) => nodes.iter().find_map(|node| find(dom, node, wanted)),
            DynamicNode::Text(_) | DynamicNode::Placeholder(_) => None,
        },
        TemplateNode::Element {
            attrs, children, ..
        } => {
            let mut is_it = false;
            let mut element = None;
            for attribute in *attrs {
                match attribute {
                    TemplateAttribute::Static { name, value, .. } => {
                        is_it |= (*name, *value) == wanted
                    }
                    TemplateAttribute::Dynamic { id } => {
                        element = element.or_else(|| node.mounted_dynamic_attribute(*id, dom));
                        is_it |= node.dynamic_attrs[*id].iter().any(|attribute| {
                            matches!(&attribute.value, AttributeValue::Text(text) if (attribute.name, text.as_str()) == wanted)
                        });
                    }
                }
            }
            if is_it {
                return element;
            }
            children
                .iter()
                .find_map(|child| find_in(dom, node, child, wanted))
        }
    }
}

/// Sends `name` to the element whose attribute has this value.
#[expect(
    clippy::panic,
    reason = "a test that sends to nobody fails, and says to whom"
)]
pub fn send<Data: 'static>(dom: &VirtualDom, wanted: (&str, &str), name: &str, data: Data) {
    let element = find(dom, dom.base_scope().root_node(), wanted)
        .unwrap_or_else(|| panic!("no element that listens has {wanted:?}"));
    set_event_converter(Box::new(SerializedHtmlEventConverter));
    let data = Rc::new(PlatformEventData::new(Box::new(data))) as Rc<dyn Any>;
    dom.runtime()
        .handle_event(name, Event::new(data, true), element);
}
