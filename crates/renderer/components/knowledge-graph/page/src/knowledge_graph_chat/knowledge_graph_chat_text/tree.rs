//! What is done to an answer once it is read, before it is drawn.

use kangentic_ui_utils_text::markdown_document_pipeline::{
    Element, ListItem, Node, Properties, PropertyValue,
};

fn is_ticket_link(node: &Node) -> bool {
    let Node::Element(element) = node else {
        return false;
    };
    let href = element.properties.get("href");
    element.tag_name == "a"
        && matches!(href, Some(PropertyValue::Text(href)) if href.starts_with("#kng-ticket-"))
}

fn element(tag_name: &str, properties: Properties, children: Vec<Node>) -> Node {
    Node::Element(Element {
        tag_name: tag_name.to_owned(),
        properties,
        children,
    })
}

/// Keeps each mark on one line with the punctuation at it. A mark is an inline block, and a browser breaks a line
/// beside one where it never would beside a word. So a mark, a `(` right before it and the punctuation right after it
/// go into one element that does not wrap.
pub fn keep_marks_with_punctuation(children: &mut [Node]) {
    for index in 0..children.len() {
        if !is_ticket_link(&children[index]) {
            if let Node::Element(element) = &mut children[index] {
                keep_marks_with_punctuation(&mut element.children);
            }
            continue;
        }
        let mut group = Vec::new();
        if let Some(Node::Text { value }) = index
            .checked_sub(1)
            .and_then(|before| children.get_mut(before))
            && value.ends_with('(')
        {
            value.pop();
            group.push(Node::text("("));
        }
        let mut after = String::new();
        if let Some(Node::Text { value }) = children.get_mut(index + 1) {
            let rest = value.trim_start_matches([',', '.', ';', ':', '!', '?', ')']);
            after = value[..value.len() - rest.len()].to_owned();
            *value = rest.to_owned();
        }
        if group.is_empty() && after.is_empty() {
            continue;
        }
        group.push(std::mem::replace(&mut children[index], Node::text("")));
        if !after.is_empty() {
            group.push(Node::text(after));
        }
        let class = PropertyValue::List(vec![ListItem::Text("whitespace-nowrap".to_owned())]);
        let properties = Properties::from_iter([("className".to_owned(), class)]);
        children[index] = element("span", properties, group);
    }
}

/// Lets a path in inline code wrap at a folder. A browser finds no place for that at a `/`, and cut a name in two. A
/// block of code scrolls, so it stays as it is.
pub fn break_paths_at_slashes(children: &mut [Node]) {
    for child in children {
        let Node::Element(child) = child else {
            continue;
        };
        match child.tag_name.as_str() {
            "pre" => {}
            "code" => {
                child.children = std::mem::take(&mut child.children)
                    .into_iter()
                    .flat_map(split_after_slashes)
                    .collect();
            }
            _ => break_paths_at_slashes(&mut child.children),
        }
    }
}

/// With a `wbr` after each `/` that has text after it.
fn split_after_slashes(node: Node) -> Vec<Node> {
    let Node::Text { value } = &node else {
        return vec![node];
    };
    let mut pieces = Vec::new();
    for piece in value.split_inclusive('/') {
        if !pieces.is_empty() {
            pieces.push(element("wbr", Properties::new(), Vec::new()));
        }
        pieces.push(Node::text(piece));
    }
    if pieces.is_empty() {
        vec![node]
    } else {
        pieces
    }
}
