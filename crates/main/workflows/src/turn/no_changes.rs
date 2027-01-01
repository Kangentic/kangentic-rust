//! The line an agent ends its turn on when its task needs no change: `workflow-no-changes.ts`.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_content::automations::final_line_match::{
    final_match_line, normalize_for_match,
};

use crate::turn::needs_owner::text_after_label;

/// The line, as every prompt tells the agent to write it.
pub const WORKFLOW_NO_CHANGES_LINE: &str = "No changes needed: <why>";

static LABEL: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"no[\s*_`~-]+changes?[\s*_`~-]+needed[\s*_`~]*(?::|\s-+\s)",
        "i",
    )
});
static BEFORE_REASON: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^[\s:*_`~,;-]+", ""));
static AFTER_REASON: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"[\s*_`~]+$", ""));

/// The reason of a reply that ends on the line. `None` when it does not, or gives no reason.
#[must_use]
pub fn no_changes_reason(reply: Option<&str>) -> Option<String> {
    let after_label = text_after_label(&LABEL, final_match_line(reply)?)?;
    let reason = AFTER_REASON.replace(&BEFORE_REASON.replace(after_label, ""), "");
    (!normalize_for_match(&reason).is_empty()).then_some(reason)
}
