//! `idle-prompt.ts`

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;

/// Whether the output draws Droid's empty input box: the prompt sign, and a cursor on nothing.
#[must_use]
pub fn draws_droid_idle_prompt(output: &str) -> bool {
    static EMPTY_INPUT: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"> ?\x1b\[[0-9;]*m\x1b\[7m \x1b\[27m", ""));
    EMPTY_INPUT.is_match(output)
}
