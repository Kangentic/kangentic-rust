//! Markdown beside what react-markdown reads and draws, and the cases of
//! `tests/unit/markdown-document-render.test.ts`.

#![expect(
    clippy::expect_used,
    reason = "a case that does not read as expected fails its test"
)]

mod pieces;

use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::core::{Mutation, Mutations};
use dioxus::prelude::*;
use dioxus_html::{
    PlatformEventData, SerializedHtmlEventConverter, SerializedPointerData, set_event_converter,
};
use futures_util::FutureExt;
use kangentic_port_fixtures::{Case, load};
use kangentic_ui_common::markdown_nodes::markdown_nodes;
use kangentic_ui_common::markdown_renderer::{
    Answer, ColorScheme, MarkdownDocumentOptions, MarkdownRenderer, default_url_transform,
};
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_utils_text::markdown_repo_link::anchor_element_ids;

/// Every case that differs is printed, not just the first.
fn every_case(recording: &str, compare: impl Fn(&Case)) {
    let mut different = 0;
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| compare(&case)));
        different += usize::from(is_same.is_err());
    }
    assert_eq!(different, 0, "cases differ");
}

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
fn an_address_a_page_may_run_is_dropped() {
    every_case("url-transform", |case| {
        case.assert_returns(&default_url_transform(&case.argument::<String>(0)));
    });
}

#[component]
fn Shows(content: String, scheme: Option<ColorScheme>) -> Element {
    use_core_provider(|| Core::new(FakeCore::default()));
    let is_file_listed = use_callback(|path: String| path == "README.de.md");
    let open_file = use_callback(|_| {});
    let scroll_to_anchor = use_callback(|_| {});
    let load_image = use_callback(|_| -> Answer { async { Ok(None) }.boxed_local() });
    let highlight = use_callback(|_| -> Answer { async { Ok(None) }.boxed_local() });
    let document_options = scheme.map(|color_scheme| MarkdownDocumentOptions {
        base_file_path: "README.cs.md".to_owned(),
        color_scheme,
        is_file_listed,
        open_file,
        scroll_to_anchor,
        load_image,
        highlight,
    });
    rsx! {
        MarkdownRenderer { content, document_options }
    }
}

/// The drawn Markdown, one piece for each tag and text.
fn drawn(content: &str, scheme: Option<ColorScheme>) -> Vec<String> {
    let content = content.to_owned();
    let mut page = VirtualDom::new_with_props(Shows, ShowsProps { content, scheme });
    page.rebuild_in_place();
    pieces::pieces(&dioxus_ssr::render(&page))
}

fn document(content: &str) -> Vec<String> {
    drawn(content, Some(ColorScheme::Dark))
}

fn has(pieces: &[String], piece: &str) -> bool {
    pieces.iter().any(|one| one == piece)
}

/// Whether the text is anywhere in the markup.
fn mentions(pieces: &[String], text: &str) -> bool {
    pieces.iter().any(|piece| piece.contains(text))
}

#[test]
fn markdown_is_drawn_as_react_markdown_draws_it() {
    every_case("markdown-markup", |case| {
        let scheme = case.argument::<bool>(1).then_some(ColorScheme::Dark);
        let drawn = drawn(&case.argument::<String>(0), scheme);
        // The element around it is of the renderer, not of react-markdown.
        case.assert_returns(&drawn[1..drawn.len() - 1].to_vec());
    });
}

const README_HEADER: &str = r#"<!-- readme-translation source-blob=0123456789abcdef -->
<p align="center">
  <a href="https://example.com"><img src="https://example.com/logo.png" alt="Logo" width="96" /></a>
</p>

<h1 align="center">Sample</h1>

<p align="center">
  <a href="LICENSE"><img src="https://img.example.com/license.svg" alt="License" /></a>
  <a href="README.de.md">Deutsch</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://example.com/board-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="https://example.com/board-light.png" />
  <source media="(min-width: 600px)" srcset="https://example.com/board-wide.png" />
  <img src="https://example.com/board-dark.png" alt="The board" width="900" />
</picture>
"#;

#[test]
fn html_is_text_outside_a_document() {
    let markup = drawn(README_HEADER, None);
    assert!(mentions(&markup, r#"<p align="center">"#));
    assert!(mentions(&markup, "<!-- readme-translation"));
    assert!(!has(&markup, "<p | align=center") && !has(&markup, "<picture"));
}

#[test]
fn a_document_keeps_the_header_github_draws() {
    let markup = document(README_HEADER);
    assert!(has(&markup, "<p | align=center"));
    assert!(mentions(&markup, "<h1 | align=center"));
    assert!(mentions(&markup, "width=96") && mentions(&markup, "width=900"));
    assert!(has(&markup, "<picture"));
    // A media query that is not a color scheme is left to the browser.
    assert!(has(
        &markup,
        "<source | media=(min-width: 600px) | srcset=https://example.com/board-wide.png"
    ));
    assert!(!mentions(&markup, "readme-translation"));
}

#[test]
fn a_picture_follows_the_theme_of_the_app() {
    let (dark, light) = (
        document(README_HEADER),
        drawn(README_HEADER, Some(ColorScheme::Light)),
    );
    assert!(has(
        &dark,
        "<source | srcset=https://example.com/board-dark.png"
    ));
    assert!(!mentions(&dark, "board-light.png"));
    assert!(has(
        &light,
        "<source | srcset=https://example.com/board-light.png"
    ));
    assert!(!mentions(
        &light,
        "srcset=https://example.com/board-dark.png"
    ));
}

#[test]
fn only_a_listed_file_is_a_link() {
    let markup = document(README_HEADER);
    assert!(has(&markup, "<a | href=README.de.md"));
    assert!(!mentions(&markup, "href=LICENSE"));
    let unlisted = markup
        .iter()
        .position(|piece| piece.contains("class=md-link-unlisted"));
    let unlisted = unlisted.expect("the link to LICENSE as text");
    assert!(markup[unlisted].contains("data-testid=markdown-link-unlisted"));
    assert!(markup[unlisted].contains("tabindex=0"));
    assert!(markup[unlisted + 1].contains("alt=License"));
}

#[test]
fn a_document_loses_what_github_strips() {
    let markup = document(
        &[
            "<script>alert(1)</script>",
            r#"<img src="x.png" onerror="alert(2)" alt="x">"#,
            r#"<p style="color: red">styled</p>"#,
            r#"<a href="https://example.com" title="A native tip">titled</a>"#,
            r#"<a href="javascript:alert(3)">bad</a>"#,
            r#"<iframe src="https://example.com"></iframe>"#,
        ]
        .join("\n\n"),
    );
    for gone in [
        "alert(1)",
        "onerror",
        "style=",
        "title=",
        "javascript:",
        "<iframe",
    ] {
        assert!(!mentions(&markup, gone), "{gone} is still there");
    }
    assert!(has(&markup, "<a | href=https://example.com"));
}

#[test]
fn only_web_addresses_of_a_source_are_kept() {
    let markup = document(&[
        "<picture>",
        r#"  <source media="(min-width: 600px)" srcset="file:///etc/hosts 1x, https://example.com/wide.png 2x" />"#,
        r#"  <source media="(min-width: 300px)" srcset="file:///etc/hosts" />"#,
        r#"  <img src="https://example.com/narrow.png" alt="Board" />"#,
        "</picture>",
    ]
    .join("\n"));
    assert!(!mentions(&markup, "file:") && !mentions(&markup, "min-width: 300px"));
    assert!(mentions(&markup, "srcset=https://example.com/wide.png 2x"));
}

#[test]
fn ids_have_a_prefix_once() {
    assert!(has(
        &document("## Install guide"),
        "<h2 | id=user-content-install-guide"
    ));
    assert!(mentions(
        &document(r#"<a name="top" id="top"></a>"#),
        "id=user-content-top"
    ));

    let markup = document("A claim.[^source]\n\n[^source]: Where it came from.");
    assert!(!mentions(&markup, "user-content-user-content-"));
    assert!(mentions(&markup, "id=user-content-fn-source"));
    assert!(mentions(&markup, "id=user-content-fnref-source"));
    let anchors: Vec<&str> = markup
        .iter()
        .flat_map(|piece| piece.split(" | "))
        .filter_map(|attribute| attribute.strip_prefix("href=#"))
        .collect();
    assert_eq!(anchors.len(), 2);
    for anchor in anchors {
        let ids = anchor_element_ids(anchor);
        assert!(
            ids.iter().any(|id| mentions(&markup, &format!("id={id}"))),
            "{anchor} leads nowhere"
        );
    }
}

#[test]
fn code_and_details_stay() {
    assert!(has(
        &document("```ts\nconst answer = 42;\n```"),
        "<code | class=language-ts"
    ));
    let markup = document("<details><summary>More</summary>\n\nHidden text.\n\n</details>");
    assert_eq!(markup[1..4], ["<details", "<summary", "More"]);
}

#[test]
fn a_picture_of_the_repository_waits_for_its_bytes() {
    assert!(has(
        &document("![Board](docs/images/board.png)"),
        "<img | alt=Board"
    ));
    let markup = document("![Spec](docs/spec.pdf)");
    assert_eq!(markup[2..4], ["<span | class=md-image-missing", "Spec"]);
}

#[test]
fn a_github_alert_is_drawn_as_one() {
    for kind in ["note", "tip", "important", "warning", "caution"] {
        let marker = format!("[!{}]", kind.to_uppercase());
        let markup = document(&format!("> {marker}\n> Read this first."));
        assert!(has(
            &markup,
            &format!("<div | class=markdown-alert markdown-alert-{kind} | data-alert={kind}")
        ));
        assert!(mentions(&markup, "Read this first."));
        assert!(!mentions(&markup, &marker) && !has(&markup, "<blockquote"));
    }
    let markup = document("> [!warning]\n>\n> Careful.");
    assert!(mentions(&markup, "data-alert=warning"));
    assert!(!markup.windows(2).any(|pair| pair == ["<p", "</p"]));
}

#[test]
fn nothing_else_is_an_alert() {
    let shares_its_line = document("> [!NOTE] not an alert");
    assert!(has(&shares_its_line, "<blockquote") && !mentions(&shares_its_line, "data-alert"));
    let forged = document(r#"<div data-alert="note">Pretend</div>"#);
    assert!(!mentions(&forged, "data-alert") && !mentions(&forged, "markdown-alert"));
    assert!(has(&document("> [!DANGER]\n> Text."), "<blockquote"));
}

/// The case of `tests/ui/task-detail-changes-markdown-links.spec.ts`. It sends a `MouseEvent` made by hand, which
/// Dioxus does not take for a press. A browser sends a `PointerEvent`.
#[test]
fn a_middle_click_on_a_listed_link_opens_nothing() {
    let content = "[Deutsch](README.de.md) [Elsewhere](https://example.com)".to_owned();
    let scheme = Some(ColorScheme::Dark);
    let mut page = VirtualDom::new_with_props(Shows, ShowsProps { content, scheme });
    let mut drawn = Mutations::default();
    page.rebuild(&mut drawn);
    let hears = drawn.edits.iter().filter_map(|edit| match edit {
        Mutation::NewEventListener { name, id } if name == "auxclick" => Some(*id),
        _ => None,
    });
    let hears: Vec<_> = hears.collect();
    // The link to a website opens, as in the original.
    assert_eq!(hears.len(), 1);
    set_event_converter(Box::new(SerializedHtmlEventConverter));
    let press = serde_json::json!({
        "alt_key": false, "ctrl_key": false, "meta_key": false, "shift_key": false, "button": 1, "buttons": 0,
        "client_x": 0.0, "client_y": 0.0, "offset_x": 0.0, "offset_y": 0.0, "page_x": 0.0, "page_y": 0.0,
        "screen_x": 0.0, "screen_y": 0.0, "pointer_id": 1, "width": 1.0, "height": 1.0, "pressure": 0.0,
        "tangential_pressure": 0.0, "tilt_x": 0, "tilt_y": 0, "twist": 0, "pointer_type": "mouse", "is_primary": true,
    });
    let press: SerializedPointerData = serde_json::from_value(press).expect("a press");
    let data = PlatformEventData::new(Box::new(press));
    let event = Event::new(Rc::new(data) as Rc<dyn std::any::Any>, true);
    page.runtime()
        .handle_event("auxclick", event.clone(), hears[0]);
    assert!(!event.default_action_enabled());
}

/// The original draws 1,500 of them. Here a page would end on them, so the innermost are drawn as text.
#[test]
fn what_nests_too_deep_is_drawn_as_text() {
    let quotes = |count: usize| format!("{} deep `code`", ">".repeat(count));
    let count = |pieces: &[String]| {
        let is_quote = |piece: &&String| piece.starts_with("<blockquote");
        pieces.iter().filter(is_quote).count()
    };
    let shallow = drawn(&quotes(98), None);
    assert_eq!(count(&shallow), 98);
    assert!(has(&shallow, "<code"));
    for pieces in [
        drawn(&quotes(490), None),
        drawn(&quotes(3000), None),
        document(&quotes(3000)),
    ] {
        assert_eq!(count(&pieces), 100);
        assert!(mentions(&pieces, "deep code") && !has(&pieces, "<code"));
    }
    let list: String = (0..240)
        .map(|depth| format!("{}- item {depth}\n", "  ".repeat(depth)))
        .collect();
    assert!(mentions(&document(&list), "item 239"));
    let html = format!("{}deep{}", "<div>".repeat(300), "</div>".repeat(300));
    assert!(mentions(&document(&html), "deep"));
}
