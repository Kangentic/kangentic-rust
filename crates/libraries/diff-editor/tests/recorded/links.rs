//! The links found in a text, against what monaco and its service for HTML find.

use kangentic_diff_editor::ranges::Position;
use kangentic_diff_editor::ranges::Range;
use kangentic_diff_editor::view::cursor::copied::System;
use kangentic_diff_editor::view::notices::links::{Leads, Link, leads, links};
use kangentic_diff_editor::view::notices::told::Word;
use kangentic_diff_editor::view::text::Text;
use kangentic_port_fixtures::load;

const ADDRESS: &str = "inmemory://model/1";

#[test]
fn finds_the_links_of_a_text() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "links") {
        let text = Text::new(&case.argument::<String>(0));
        let found = links(&text, &case.argument::<String>(1), ADDRESS);
        let found: Vec<_> = found
            .into_iter()
            .map(|Link { range, url }| {
                (range.start.line, range.start.column, range.end.column, url)
            })
            .collect();
        case.assert_returns(&found);
    }
}

/// Better than the original: a bracket that a link leaves open counts for that link alone. In monaco the next link of the
/// line then goes on over each blank to the end of the line. No recording has such a line.
#[test]
fn a_link_ends_at_a_blank_when_one_before_it_left_a_bracket_open() {
    let found = |line: &str| {
        let found = links(&Text::new(line), "plaintext", ADDRESS).into_iter();
        let found = found.map(|Link { range, url }| (range.start.column, range.end.column, url));
        found.collect::<Vec<_>>()
    };
    let link = |from: usize, to: usize, url: &str| (from, to, url.to_owned());
    assert_eq!(
        found("\"http://a.example/[b\" http://a.example/c and more"),
        [
            link(2, 21, "http://a.example/[b"),
            link(23, 41, "http://a.example/c"),
        ]
    );
    // Within one link a blank in brackets still belongs to it.
    assert_eq!(
        found("http://a.example/[b c] and more"),
        [link(1, 23, "http://a.example/[b c]")]
    );
}

/// `_MODEL_SYNC_LIMIT`: 50 MB, and the ends of the lines count too. No recording has a text that long.
#[test]
fn looks_for_no_links_in_a_text_past_50_million() {
    let limit = 50 * 1024 * 1024;
    let link = "http://a.example\n";
    let longest = Text::new(&format!("{link}{}", " ".repeat(limit - link.len())));
    assert_eq!(longest.length(), limit);
    assert_eq!(links(&longest, "plaintext", ADDRESS).len(), 1);
    let past = Text::new(&format!("{link}{}", " ".repeat(limit - link.len() + 1)));
    assert_eq!(links(&past, "plaintext", ADDRESS), []);
}

/// The title of what is told of a link, and what the browser may know of it. Monaco exports neither `getHoverMessage` nor
/// what draws it, so no recording reaches them. These are the answers of their code, run by itself.
#[test]
fn tells_where_a_link_goes() {
    let told = |url: &str, system: System| {
        let link = Link {
            range: Range::new(Position::new(1, 1), Position::new(1, 2)),
            url: url.to_owned(),
        };
        let words = link.message(system).words.into_iter();
        let told = words.filter_map(|word| match word {
            Word::Link { title, href, .. } => Some((title, href)),
            _ => None,
        });
        told.collect::<Vec<_>>()
    };
    for (url, title, is_known) in [
        (
            "https://a.example/b?c=d&e=f#g",
            "https://a.example/b?c=d&e=f#g",
            true,
        ),
        ("http://_host_/x", "http://_host_/x", false),
        ("http://_/x", "http://_/x", true),
        ("http://_a_b/x", "http://_a_b/x", true),
        ("https://a.example/a\\_b", "https://a.example/a_b", true),
        ("https://a.example/(x)", "https://a.example/(x)", true),
        ("https://a.example/a b", "https://a.example/a%20b", true),
        ("HTTP://A.EXAMPLE/x", "HTTP://A.EXAMPLE/x", true),
        ("FILE:///tmp/a", "FILE:///tmp/a", false),
    ] {
        let href = if is_known { title } else { "" };
        assert_eq!(
            told(url, System::Windows),
            [(title.to_owned(), href.to_owned())]
        );
    }
    for (url, on_windows, elsewhere) in [
        ("file:///C:/a%20b?q#L3", "c:\\a b#L3", "c:/a b#L3"),
        ("file:///c%3A/a/b.ts", "c:\\a\\b.ts", "c:/a/b.ts"),
        (
            "file://host/share/x",
            "\\\\host\\share\\x",
            "//host/share/x",
        ),
        ("file://host", "\\", "/"),
        ("file:///tmp/a%23b", "\\tmp\\a#b", "/tmp/a#b"),
    ] {
        assert_eq!(
            told(url, System::Windows),
            [(on_windows.to_owned(), String::new())]
        );
        assert_eq!(
            told(url, System::Linux),
            [(elsewhere.to_owned(), String::new())]
        );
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
    assert_eq!(
        leads("inmemory://model/1#3,14"),
        Leads::To(Position::new(3, 14))
    );
}
