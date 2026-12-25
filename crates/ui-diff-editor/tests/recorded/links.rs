//! The links found in a text, against what monaco and its service for HTML find.

use kangentic_port_fixtures::load;
use kangentic_ui_diff_editor::ranges::Position;
use kangentic_ui_diff_editor::view::links::{Leads, Link, leads, links};
use kangentic_ui_diff_editor::view::text::Text;

const ADDRESS: &str = "inmemory://model/1";

#[test]
fn finds_the_links_of_a_text() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "links") {
        let text = Text::new(&case.argument::<String>(0));
        let found = links(&text, &case.argument::<String>(1), ADDRESS);
        let found: Vec<_> = found
            .into_iter()
            .map(|Link { range, url }| (range.start.line, range.start.column, range.end.column, url))
            .collect();
        case.assert_returns(&found);
    }
}

/// `openerService.js` and `codeEditorService.js`: only the web is opened, and a place in the text itself.
#[test]
fn knows_where_a_link_leads() {
    let leads = |url: &str| leads(url, ADDRESS);
    assert_eq!(leads("HTTPS://a.example"), Leads::Outside);
    assert_eq!(leads("http://a.example"), Leads::Outside);
    assert_eq!(leads("file:///a"), Leads::Nowhere);
    assert_eq!(leads("a.html"), Leads::Nowhere);
    assert_eq!(leads(ADDRESS), Leads::Nowhere);
    assert_eq!(leads("inmemory://model/1#3,14"), Leads::To(Position::new(3, 14)));
}
