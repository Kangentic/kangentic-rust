use kangentic_ui_helpers_text::markdown_paste_html::{PasteError, convert_html_to_markdown};

use crate::cases;

#[test]
fn pasted_html() {
    for name in ["convert-html-to-markdown", "convert-html-to-markdown-random"] {
        for case in cases(name) {
            case.assert_returns(&convert_html_to_markdown(&case.argument::<String>(0)).ok());
        }
    }
}

/// A browser gives a table's rows with the head's first. The recording's parser does not.
#[test]
fn the_heading_row_is_the_first_of_the_head() {
    let html = "<table><tfoot><tr><td>f</td></tr></tfoot><thead><tr><th>a</th></tr></thead></table>";
    assert_eq!(
        convert_html_to_markdown(html).as_deref(),
        Ok("| f |\n| a |\n| --- |")
    );
}

#[test]
fn refuses_html_that_nests_too_deep() {
    let html = "<div>".repeat(3_000);
    assert_eq!(convert_html_to_markdown(&html), Err(PasteError::TooDeep));
}
