//! What the components drew, as `fixtures/record/pop-out-page.ts` writes it, and clicks on it.

use std::rc::Rc;

use dioxus::core::{
    AttributeValue, DynamicNode, ElementId, TemplateAttribute, TemplateNode, VNode,
};
use dioxus::prelude::*;
use dioxus_html::{
    PlatformEventData, SerializedHtmlEventConverter, SerializedMouseData, set_event_converter,
};

enum Drawn {
    Text(String),
    Element {
        tag: &'static str,
        attributes: Vec<(&'static str, String)>,
        click: Option<ElementId>,
        inside: Vec<Drawn>,
    },
}

fn draw(dom: &VirtualDom, node: &VNode, drawn: &mut Vec<Drawn>) {
    for root in node.template.roots {
        draw_template(dom, node, root, drawn);
    }
}

fn draw_template(dom: &VirtualDom, node: &VNode, template: &TemplateNode, drawn: &mut Vec<Drawn>) {
    match template {
        TemplateNode::Text { text } => drawn.push(Drawn::Text((*text).to_owned())),
        TemplateNode::Dynamic { id } => match &node.dynamic_nodes[*id] {
            DynamicNode::Component(component) => {
                let scope = component.mounted_scope(*id, node, dom).unwrap();
                draw(dom, scope.root_node(), drawn);
            }
            DynamicNode::Text(text) => drawn.push(Drawn::Text(text.value.clone())),
            DynamicNode::Fragment(nodes) => {
                for node in nodes {
                    draw(dom, node, drawn);
                }
            }
            DynamicNode::Placeholder(_) => {}
        },
        TemplateNode::Element {
            tag,
            attrs,
            children,
            ..
        } => {
            let mut attributes = Vec::new();
            let mut click = None;
            for attribute in *attrs {
                match attribute {
                    TemplateAttribute::Static { name, value, .. } => {
                        attributes.push((*name, (*value).to_owned()))
                    }
                    TemplateAttribute::Dynamic { id } => {
                        // The lines of an icon.
                        let is_shown =
                            |attribute: &&Attribute| attribute.name != "dangerous_inner_html";
                        for attribute in node.dynamic_attrs[*id].iter().filter(is_shown) {
                            let text = match &attribute.value {
                                AttributeValue::Text(text) => Some(text.clone()),
                                AttributeValue::Float(number) => Some(number.to_string()),
                                AttributeValue::Int(number) => Some(number.to_string()),
                                AttributeValue::Bool(flag) => Some(flag.to_string()),
                                AttributeValue::Listener(_) if attribute.name == "onclick" => {
                                    click = node.mounted_dynamic_attribute(*id, dom);
                                    None
                                }
                                AttributeValue::Listener(_)
                                | AttributeValue::Any(_)
                                | AttributeValue::None => None,
                            };
                            attributes.extend(text.map(|text| (attribute.name, text)));
                        }
                    }
                }
            }
            attributes.sort_unstable();
            let mut inside = Vec::new();
            for child in *children {
                draw_template(dom, node, child, &mut inside);
            }
            drawn.push(Drawn::Element {
                tag,
                attributes,
                click,
                inside,
            });
        }
    }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

/// Whether this is what a tooltip explains: it got the attributes of the tip.
fn has_tip(drawn: &Drawn) -> bool {
    matches!(drawn, Drawn::Element { attributes, .. } if attributes.iter().any(|(name, _)| *name == "data-tip"))
}

fn write(drawn: &[Drawn], text: &mut String) {
    for one in drawn {
        match one {
            Drawn::Text(inner) => text.push_str(&escaped(inner)),
            Drawn::Element {
                tag,
                attributes,
                inside,
                ..
            } => {
                let is_tooltip = attributes.contains(&("of", "Tooltip".to_owned()));
                assert!(
                    !is_tooltip || inside.iter().all(has_tip),
                    "a tooltip explains nothing"
                );
                text.push_str(&format!("<{tag}"));
                for (name, value) in attributes.iter().filter(|(name, _)| *name != "data-tip") {
                    text.push_str(&format!(" {name}=\"{}\"", escaped(value)));
                }
                text.push('>');
                if *tag != "svg" {
                    write(inside, text);
                }
                text.push_str(&format!("</{tag}>"));
            }
        }
    }
}

fn find(drawn: &[Drawn], wanted: &str) -> Option<ElementId> {
    drawn.iter().find_map(|one| {
        let Drawn::Element {
            attributes,
            click,
            inside,
            ..
        } = one
        else {
            return None;
        };
        let is_named = attributes
            .iter()
            .any(|(name, value)| matches!(*name, "data-testid" | "aria-label") && value == wanted);
        if is_named {
            *click
        } else {
            find(inside, wanted)
        }
    })
}

fn all(dom: &VirtualDom) -> Vec<Drawn> {
    let mut drawn = Vec::new();
    draw(dom, dom.base_scope().root_node(), &mut drawn);
    drawn
}

pub fn written(dom: &VirtualDom) -> String {
    let mut text = String::new();
    write(&all(dom), &mut text);
    text
}

/// Clicks the element with this test id or label.
pub fn click(dom: &VirtualDom, name: &str) {
    let element =
        find(&all(dom), name).unwrap_or_else(|| panic!("nothing to click is called {name}"));
    set_event_converter(Box::new(SerializedHtmlEventConverter));
    let data = PlatformEventData::new(Box::new(SerializedMouseData::default()));
    let event = Event::new(Rc::new(data) as Rc<dyn std::any::Any>, true);
    dom.runtime().handle_event("click", event, element);
}
