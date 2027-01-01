//! What html5ever may ask of a tree, but does not for the HTML of a document or a clipboard.

use html5ever::interface::tree_builder::{ElementFlags, NodeOrText, TreeSink};
use html5ever::tendril::StrTendril;
use html5ever::{Attribute, LocalName, QualName, ns};

use super::{DOCUMENT, Handle, Kind, Sink};

fn element(sink: &Sink, name: &str) -> Handle {
    let name = QualName::new(None, ns!(html), LocalName::from(name));
    sink.create_element(name, Vec::new(), ElementFlags::default())
}

fn text(text: &str) -> NodeOrText<Handle> {
    NodeOrText::AppendText(StrTendril::from(text))
}

fn children(sink: &Sink, id: usize) -> Vec<usize> {
    sink.nodes.borrow()[id].children.clone()
}

/// The texts and comments that lie directly in a node.
fn texts(sink: &Sink, id: usize) -> Vec<String> {
    let nodes = sink.nodes.borrow();
    let texts = nodes[id]
        .children
        .iter()
        .filter_map(|&child| match &nodes[child].kind {
            Kind::Text(text) | Kind::Comment(text) => Some(text.clone()),
            Kind::Document | Kind::Element { .. } => None,
        });
    texts.collect()
}

#[test]
fn an_instruction_is_a_comment_and_a_doctype_is_nothing() {
    let sink = Sink::new();
    let document = sink.get_document();
    let instruction = sink.create_pi("xml".into(), "version".into());
    sink.append(&document, NodeOrText::AppendNode(instruction));
    sink.append_doctype_to_document("html".into(), StrTendril::new(), StrTendril::new());
    assert_eq!(texts(&sink, DOCUMENT), ["version"]);
    assert_eq!(children(&sink, DOCUMENT).len(), 1);
}

#[test]
fn text_goes_before_a_table_on_the_page_and_else_into_what_was_open_before() {
    let sink = Sink::new();
    let (body, table) = (element(&sink, "body"), element(&sink, "table"));
    sink.append_based_on_parent_node(&table, &body, text("into"));
    assert_eq!(texts(&sink, body.id), ["into"]);
    sink.append(&body, NodeOrText::AppendNode(table.clone()));
    let moved = element(&sink, "b");
    sink.append_based_on_parent_node(&table, &body, NodeOrText::AppendNode(moved.clone()));
    sink.append_based_on_parent_node(&table, &body, text("before"));
    assert_eq!(texts(&sink, body.id), ["into", "before"]);
    assert_eq!(children(&sink, body.id)[1], moved.id);
}

/// Without a place on the page there is no place before it, and what should have gone there is on no page.
#[test]
fn nothing_goes_before_an_element_that_is_on_no_page() {
    let sink = Sink::new();
    let (body, alone, moved) = (
        element(&sink, "body"),
        element(&sink, "p"),
        element(&sink, "b"),
    );
    sink.append(&body, NodeOrText::AppendNode(moved.clone()));
    sink.append_before_sibling(&alone, NodeOrText::AppendNode(moved));
    sink.append_before_sibling(&alone, text("a"));
    assert!(children(&sink, body.id).is_empty() && children(&sink, alone.id).is_empty());
}

#[test]
fn only_a_template_has_contents_and_only_an_element_attributes() {
    let sink = Sink::new();
    let paragraph = element(&sink, "p");
    assert_eq!(sink.get_template_contents(&paragraph).id, paragraph.id);

    let attribute = |name: &str, value: &str| Attribute {
        name: QualName::new(None, ns!(), LocalName::from(name)),
        value: value.into(),
    };
    let comment = sink.create_comment("c".into());
    sink.add_attrs_if_missing(&comment, vec![attribute("id", "a")]);
    sink.add_attrs_if_missing(&paragraph, vec![attribute("id", "a")]);
    let more = vec![attribute("id", "b"), attribute("class", "c")];
    sink.add_attrs_if_missing(&paragraph, more);
    let nodes = sink.nodes.borrow();
    assert!(matches!(&nodes[comment.id].kind, Kind::Comment(text) if text == "c"));
    let Kind::Element { attributes, .. } = &nodes[paragraph.id].kind else {
        panic!("a paragraph is an element");
    };
    let values = attributes.iter().map(|attribute| &*attribute.value);
    assert!(values.eq(["a", "c"]));
}

#[test]
fn html_starts_again_in_no_text() {
    let sink = Sink::new();
    let comment = sink.create_comment("c".into());
    assert!(!sink.is_mathml_annotation_xml_integration_point(&comment));
}
