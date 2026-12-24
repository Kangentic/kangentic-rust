use kangentic_ui_helpers_text::strip_markdown::strip_markdown;

use crate::cases;

#[test]
fn strips_markdown() {
    for name in [
        "strip-markdown",
        "strip-markdown-random",
        "strip-markdown-random-links",
    ] {
        for case in cases(name) {
            case.assert_returns(&strip_markdown(&case.argument::<String>(0)));
        }
    }
}
