//! The line an agent ends its turn on when only the owner can decide: `workflow-needs-owner.ts`.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_content::automations::final_line_match::{
    final_match_line, normalize_for_match,
};

/// The line, as every prompt tells the agent to write it.
pub const WORKFLOW_NEEDS_OWNER_LINE: &str = "Needs owner: <the question>";

static LABEL: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"needs[\s*_`~-]*owner[\s*_`~]*(?::|\s-+\s|[.!?\s*_`~]*$)",
        "i",
    )
});
static BEFORE_QUESTION: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^[\s:*_`~.,;-]+", ""));
static AFTER_QUESTION: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"[\s*_`~]+$", ""));

/// The question of a reply that ends on the line: empty when the line names none, and `None` when the reply
/// does not end on it.
#[must_use]
pub fn needs_owner_question(reply: Option<&str>) -> Option<String> {
    let after_label = text_after_label(&LABEL, final_match_line(reply)?)?;
    let question = AFTER_QUESTION.replace(&BEFORE_QUESTION.replace(after_label, ""), "");
    Some(if normalize_for_match(&question).is_empty() {
        String::new()
    } else {
        question
    })
}

/// What follows the label, on a line with nothing but markup before it.
pub(crate) fn text_after_label<'line>(label: &JsRegex, line: &'line str) -> Option<&'line str> {
    let found = label.captures(line)?.get(0)?;
    normalize_for_match(&line[..found.start()])
        .is_empty()
        .then(|| &line[found.end()..])
}
