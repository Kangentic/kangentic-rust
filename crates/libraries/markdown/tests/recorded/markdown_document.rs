use kangentic_markdown::markdown_alert_kinds::MarkdownAlertKind;
use kangentic_markdown::markdown_document_pipeline::{
    Element, Node, PipelineError, document_nodes,
};

use crate::every_case;

#[test]
fn the_tables_are_the_ones_of_the_libraries() {
    every_case("markdown-tables", |case| {
        let table: String = case.argument(0);
        case.assert_returns(&match table.as_str() {
            "html" => include_str!("../../src/markdown_document_pipeline/html-properties.txt"),
            "svg" => include_str!("../../src/markdown_document_pipeline/svg-properties.txt"),
            _ => include_str!("../../src/markdown_document_pipeline/slug-dropped.txt"),
        });
    });
}

#[test]
fn alert_kinds() {
    every_case("markdown-alert-kinds", |case| {
        let name: String = case.argument(0);
        case.assert_returns(&MarkdownAlertKind::from_name(&name).is_some());
    });
}

#[test]
fn document_nodes_as_written() {
    every_case("markdown-document-nodes", |case| {
        case.assert_result(&document_nodes(&case.argument::<Vec<Node>>(0)));
    });
}

#[test]
fn document_nodes_at_random() {
    every_case("markdown-document-nodes-random", |case| {
        case.assert_result(&document_nodes(&case.argument::<Vec<Node>>(0)));
    });
}

fn nested(depth: usize) -> Node {
    (0..depth).fold(Node::text("x"), |inside, _| {
        Node::Element(Element {
            tag_name: "div".to_owned(),
            children: vec![inside],
            ..Element::default()
        })
    })
}

/// 1 MB. One that did not fit would end the app, where the original draws an error.
#[test]
fn the_deepest_document_fits_the_stack_of_a_browser_engine() {
    let run = std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(|| document_nodes(&[nested(500)]).is_ok())
        .unwrap();
    assert!(run.join().unwrap());
}

/// The original throws `Maximum call stack size exceeded` for such a document.
#[test]
fn refuses_a_document_too_deep_to_draw() {
    let deep_html = vec![Node::Raw {
        value: "<div>".repeat(3_000),
    }];
    assert_eq!(document_nodes(&deep_html), Err(PipelineError::TooDeep));

    assert_eq!(
        document_nodes(&[nested(1_500)]),
        Err(PipelineError::TooDeep)
    );
}
