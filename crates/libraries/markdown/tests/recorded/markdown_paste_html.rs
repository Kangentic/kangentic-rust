use kangentic_markdown::markdown_paste_html::{PasteError, convert_html_to_markdown};

use crate::every_case;

#[test]
fn pasted_html() {
    for name in [
        "convert-html-to-markdown",
        "convert-html-to-markdown-random",
    ] {
        every_case(name, |case| {
            case.assert_returns(&convert_html_to_markdown(&case.argument::<String>(0)).ok());
        });
    }
}

/// A browser gives a table's rows with the head's first. The recording's parser does not.
#[test]
fn the_heading_row_is_the_first_of_the_head() {
    let html =
        "<table><tfoot><tr><td>f</td></tr></tfoot><thead><tr><th>a</th></tr></thead></table>";
    assert_eq!(
        convert_html_to_markdown(html).as_deref(),
        Ok("| f |\n| a |\n| --- |")
    );
}

/// Chromium 156 gives these elements a `type` property and no `checked` one. The recording's parser gives them
/// neither.
#[test]
fn any_element_with_a_checkbox_type_is_a_box() {
    let converted =
        |item: &str| convert_html_to_markdown(&format!("<ul><li>{item}x</li></ul>")).unwrap();
    for name in ["a", "object", "ul"] {
        let element = |value: &str| format!("<{name} type=\"{value}\" checked>l</{name}>");
        assert_eq!(converted(&element("checkbox")), "*   [ ] x");
        assert!(!converted(&element("CheckBox")).contains("[ ]"));
    }
    assert_eq!(converted("<b type=\"checkbox\">l</b>"), "*   **l**x");
}

#[test]
fn refuses_html_that_nests_too_deep() {
    let html = "<div>".repeat(3_000);
    assert_eq!(convert_html_to_markdown(&html), Err(PasteError::TooDeep));
}
