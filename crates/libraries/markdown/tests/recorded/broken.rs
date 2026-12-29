//! Texts nobody writes on purpose, and what has to hold for them all the same: no panic, no endless loop, and no more
//! nodes than the text has characters for. `PROPTEST_CASES=100000 cargo test -p kangentic-markdown broken` runs many more.

use kangentic_markdown::markdown_attributes::attributes;
use kangentic_markdown::markdown_document_pipeline::{Node, document_nodes};
use kangentic_markdown::markdown_nodes::markdown_nodes;
use kangentic_markdown::markdown_paste_html::convert_html_to_markdown;
use kangentic_markdown::strip_markdown::strip_markdown;
use proptest::prelude::*;

#[rustfmt::skip]
const PIECES: &[&str] = &[
    "\n", "\n\n", "\r\n", "\r", "\t", "    ", " ", "\0", "\u{feff}", "\u{e000}", "\u{e001}", "\u{202e}",
    "\u{5d0}\u{5d1}", "\u{4e2d}", "\u{1f389}", "*", "**", "_", "~~", "`", "``", "```", "# ", "- ", "- [ ]",
    "- [x] ", "1. ", "999999999. ", "> ", "|", "|-|", "[", "]", "](", "][", "]: ", "[^1]", "[^1]: ", "![",
    "(", ")", "<", ">", "</", "<!--", "-->", "<![CDATA[", "<?", "&#", "&amp;", "&#x110000;", "\\", "http://",
    "https://a.b/", "www.", "xmpp:", "mailto:", "a@b.c", "a@b.c ", "@", ".", "://", "<b>", "</b>", "<table>",
    "<tr>", "<td>", "</thead>", "<select>", "<option>", "<template>", "<textarea>", "<svg>", "<math>",
    "<p.a#b>", "<a href=\"", "\"", "=", "<li>", "<ul>", "<input type=checkbox checked>", "<pre>", "<code>",
    "[!NOTE]", "<ol start=99999999999999999999>",
];

fn broken() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        4 => proptest::sample::select(PIECES).prop_map(str::to_owned),
        1 => "\\PC{0,4}",
        1 => any::<char>().prop_map(String::from),
    ];
    proptest::collection::vec(piece, 0..40).prop_map(|pieces| pieces.concat())
}

/// Counts the nodes, and writes the attributes of each.
fn walked(nodes: &[Node]) -> usize {
    let inside = nodes.iter().map(|node| match node {
        Node::Element(element) => {
            let written = attributes(element, &[]);
            assert!(written.is_sorted_by_key(|attribute| attribute.name));
            walked(&element.children)
        }
        _ => 0,
    });
    nodes.len() + inside.sum::<usize>()
}

proptest! {
    #[test]
    fn broken_markdown_is_read(text in broken()) {
        let nodes = markdown_nodes(&text, "a-");
        prop_assert!(walked(&nodes) <= 40 * (text.len() + 1), "{} nodes", walked(&nodes));
        if let Ok(document) = document_nodes(&nodes) {
            prop_assert!(walked(&document) <= 40 * (text.len() + 1));
        }
    }

    #[test]
    fn broken_html_is_read(html in broken()) {
        if let Ok(markdown) = convert_html_to_markdown(&html) {
            prop_assert!(markdown.len() <= 200 * (html.len() + 1));
        }
        if let Ok(document) = document_nodes(&[Node::Raw { value: html.clone() }]) {
            prop_assert!(walked(&document) <= 40 * (html.len() + 1));
        }
    }

    #[test]
    fn broken_text_is_stripped(text in broken()) {
        prop_assert!(strip_markdown(&text).len() <= text.len() + 1);
    }
}

/// Each would take minutes if the work for a piece grew with all the pieces before it, twice over.
#[test]
fn a_very_long_text_of_one_piece_is_read() {
    for piece in PIECES {
        let text = piece.repeat(2_000);
        let nodes = markdown_nodes(&text, "");
        let _ = document_nodes(&nodes);
        let _ = strip_markdown(&text);
        let _ = convert_html_to_markdown(&text);
    }
}
