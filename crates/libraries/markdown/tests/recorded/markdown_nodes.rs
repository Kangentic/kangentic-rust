//! Markdown as nodes, and their properties as attributes, beside react-markdown and React.

use dioxus::core::AttributeValue;
use kangentic_markdown::markdown_attributes::{attributes, text};
use kangentic_markdown::markdown_document_pipeline::{Element, Node, PropertyValue};
use kangentic_markdown::markdown_nodes::markdown_nodes;

use crate::{cases, every_case};

#[test]
fn markdown_is_read_as_react_markdown_reads_it() {
    every_case("markdown-nodes", |case| {
        let prefix = if case.argument(1) {
            ""
        } else {
            "user-content-"
        };
        case.assert_returns(&markdown_nodes(&case.argument::<String>(0), prefix));
    });
}

#[test]
fn markdown_at_random_is_read_as_react_markdown_reads_it() {
    every_case("markdown-nodes-random", |case| {
        case.assert_returns(&markdown_nodes(
            &case.argument::<String>(0),
            "user-content-",
        ));
    });
}

/// What the README names as different. One that agrees now has to leave the list.
#[test]
fn each_difference_the_readme_names_is_still_one() {
    every_case("markdown-nodes-differ", |case| {
        let markdown: String = case.argument(0);
        let theirs: Vec<Node> = case.argument(1);
        let ours = markdown_nodes(&markdown, "user-content-");
        assert_ne!(ours, theirs, "{markdown:?}");
    });
}

/// `name=value` for each, as the recording has them.
fn written(element: &Element, without: &[&str]) -> Vec<String> {
    let attributes = attributes(element, without);
    assert!(attributes.is_sorted_by_key(|attribute| attribute.name));
    let mut written: Vec<String> = attributes
        .iter()
        .map(|attribute| match &attribute.value {
            AttributeValue::Text(text) => format!("{}={text}", attribute.name),
            AttributeValue::Bool(true) => format!("{}=", attribute.name),
            other => format!("{} is {other:?}", attribute.name),
        })
        .collect();
    written.sort();
    written
}

#[test]
fn properties_are_written_as_react_writes_them() {
    every_case("markdown-attributes", |case| {
        case.assert_returns(&written(&case.argument::<Element>(0), &[]));
    });
}

#[test]
fn a_property_can_be_left_out_and_read_by_itself() {
    let nodes = markdown_nodes("[a](https://a.example \"b\")", "");
    let [Node::Element(paragraph)] = nodes.as_slice() else {
        panic!("one paragraph, not {nodes:?}");
    };
    let [Node::Element(link)] = paragraph.children.as_slice() else {
        panic!("one link, not {paragraph:?}");
    };
    assert_eq!(written(link, &["href"]), ["title=b"]);
    assert_eq!(text(link, "href").as_deref(), Some("https://a.example"));
    assert_eq!(text(link, "src"), None);
    let flag = Element {
        properties: [("disabled".to_owned(), PropertyValue::Flag(true))].into(),
        ..Element::default()
    };
    assert_eq!(text(&flag, "disabled").as_deref(), Some("true"));
}

/// The original draws 1,500 of them. Here a page would end on them, so the innermost are one text.
#[test]
fn what_nests_too_deep_is_one_text() {
    assert_eq!(
        innermost(" a `b` *c*\nd <i>e</i>").trim(),
        "a b c\nd <i>e</i>"
    );
    assert_eq!(innermost("     a\n").trim(), "a");
    assert_eq!(innermost(" <div>\n").trim(), "<div>");
}

/// The text in the innermost element, with `markdown` in 3,000 quotes.
fn innermost(markdown: &str) -> String {
    let mut nodes = markdown_nodes(&format!("{}{markdown}", ">".repeat(3_000)), "");
    let mut depth = 0;
    let innermost = loop {
        let inner = nodes.iter().find_map(|node| match node {
            Node::Element(element) => Some(element.children.clone()),
            _ => None,
        });
        match inner {
            Some(children) => nodes = children,
            None => break nodes,
        }
        depth += 1;
    };
    assert_eq!(depth, 200);
    let texts = innermost.iter().filter_map(|node| match node {
        Node::Text { value } => Some(value.as_str()),
        _ => None,
    });
    let texts: Vec<&str> = texts.collect();
    assert_eq!(texts.len(), innermost.len(), "only text in {innermost:?}");
    texts.concat()
}

/// comrak calls itself for each address in a line, and 1 MB is what a page has.
#[test]
fn a_line_of_very_many_mail_addresses_fits_the_stack_of_a_page() {
    for address in [
        "a@b.example ",
        "<a@b.example ",
        "a&#64;b.example ",
        "a&commat;b.example ",
    ] {
        let read = || markdown_nodes(&address.repeat(20_000), "");
        let thread = std::thread::Builder::new().stack_size(1024 * 1024);
        let nodes = thread.spawn(read).expect("a thread").join();
        let nodes = nodes.expect("the text fits");
        let [Node::Element(paragraph)] = nodes.as_slice() else {
            panic!("one paragraph, not {}", nodes.len());
        };
        let is_link = |node: &&Node| matches!(node, Node::Element(link) if link.tag_name == "a");
        let links = paragraph.children.iter().filter(is_link).count();
        assert_eq!(links, 20_000, "{address}");
    }
}

#[test]
fn every_recording_has_cases() {
    for name in [
        "markdown-nodes",
        "markdown-nodes-random",
        "markdown-attributes",
    ] {
        assert!(cases(name).len() > 100, "{name}");
    }
}
