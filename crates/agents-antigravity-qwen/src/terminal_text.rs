//! What both adapters read out of a terminal and a command.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;

/// A terminal's text without its control sequences and its titles.
pub(crate) fn without_control_codes(data: &str) -> String {
    static CONTROL: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\x1b\[[0-9;?]*[a-zA-Z]", "g"));
    static SYSTEM_COMMAND: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"\x1b\][^\x07\x1b]*[\x07\x1b]", "g"));
    SYSTEM_COMMAND.replace_all(&CONTROL.replace_all(data, ""), "")
}

/// What follows `--model` in a command, before the flag of its prompt.
pub(crate) fn model_flag_value(command: &str) -> Option<&str> {
    static PROMPT_FLAG: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\s-[ip]\s", ""));
    static MODEL_FLAG: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#"--model\s+(?:"([^"]+)"|'([^']+)'|(\S+))"#, ""));
    let prompt_flag = PROMPT_FLAG
        .captures(command)
        .and_then(|found| Some(found.get(0)?.start()));
    let flags = &command[..prompt_flag.unwrap_or(command.len())];
    let found = MODEL_FLAG.captures(flags)?;
    Some((1..=3).find_map(|group| found.get(group))?.as_str())
}
