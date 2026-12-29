use kangentic_markdown::strip_markdown::strip_markdown;

use crate::every_case;

#[test]
fn strips_markdown() {
    for name in [
        "strip-markdown",
        "strip-markdown-random",
        "strip-markdown-random-links",
    ] {
        every_case(name, |case| {
            case.assert_returns(&strip_markdown(&case.argument::<String>(0)));
        });
    }
}
