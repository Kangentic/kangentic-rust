//! `background-shell-hint-bridge.js`, and the match of a background launch it shares with the event bridge.
//!
//! The hint tells an agent, beside a tool's result, that the background command it just started keeps its task
//! marked as working, and how to say the command is a service.

use super::json::{
    Json, Units, find, first, includes, list_includes, map_texts, replace_all, same, units,
    value_at_path,
};
use super::{MAX_INPUT_UNITS, is_longer_than, spec};

const SHELL_ID_PLACEHOLDER: &str = "{{shellId}}";

/// How much of a tool's result is searched for an id.
const SCAN_CAP: usize = 64 * 1024;

/// The longest id a background shell can have.
const LONGEST_ID: usize = 64;

/// A character of `[\w-]`, which JavaScript reads as ASCII only.
fn is_id_unit(unit: u16) -> bool {
    u8::try_from(unit).is_ok_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// `/^[\w-]{1,64}$/`
pub(super) fn is_shell_id(text: &[u16]) -> bool {
    (1..=LONGEST_ID).contains(&text.len()) && text.iter().copied().all(is_id_unit)
}

fn condition_holds(root: &Json, condition: &Json) -> bool {
    condition.is_truthy()
        && same(
            value_at_path(Some(root), condition.named("path")),
            condition.named("equals"),
        )
}

/// The run of id characters at `start`, when `after` follows it directly. The run is read one past the longest
/// id, so one that is too long still reads as too long.
fn id_run_at<'text>(text: &'text [u16], start: usize, after: &[u16]) -> Option<&'text [u16]> {
    let rest = text.get(start..)?;
    let length = first(rest, LONGEST_ID + 1)
        .iter()
        .take_while(|unit| is_id_unit(**unit))
        .count();
    (length > 0 && rest[length..].starts_with(after)).then(|| &rest[..length])
}

/// The id between the source's `before` and `after` in a text. With `atStart`, only a `before` that opens the
/// text counts.
fn id_in_text<'text>(text: &'text [u16], before: &[u16], source: &Json) -> Option<&'text [u16]> {
    if before.is_empty() {
        return None;
    }
    let after = source
        .named("after")
        .and_then(Json::as_text)
        .unwrap_or_default();
    let scanned = first(text, SCAN_CAP);
    if source.named("atStart") == Some(&Json::Bool(true)) {
        return scanned
            .starts_with(before)
            .then(|| id_run_at(scanned, before.len(), after))
            .flatten();
    }
    let mut from = 0;
    while let Some(index) = find(scanned, before, from) {
        if let Some(id) = id_run_at(scanned, index + before.len(), after) {
            return Some(id);
        }
        from = index + 1;
    }
    None
}

fn id_from_sources(root: &Json, sources: Option<&Json>) -> Option<Units> {
    let sources = sources.and_then(Json::as_list).unwrap_or_default();
    sources
        .iter()
        .filter(|source| source.is_truthy())
        .find_map(|source| {
            let value = value_at_path(Some(root), source.named("path"));
            let candidate = if let Some(before) = source.named("before").and_then(Json::as_text) {
                id_in_text(value?.as_text()?, before, source)?.to_vec()
            } else if matches!(source.named("pattern"), Some(Json::Text(_))) {
                // Settings from before ids were framed by literal text can still send a pattern. It reads nothing.
                return None;
            } else {
                match value? {
                    value @ (Json::Text(_) | Json::Number(_)) => value.to_text(),
                    _ => return None,
                }
            };
            is_shell_id(&candidate).then_some(candidate)
        })
}

/// A call that starts or stops something in the background.
pub(super) struct BackgroundCall {
    pub tool: Units,
    pub id: Units,
}

/// `matchBackgroundCall(root, match)`: the call that `rule` describes, when the hook's input is one.
pub(super) fn match_background_call(root: Option<&Json>, rule: &Json) -> Option<BackgroundCall> {
    let root = root.filter(|root| root.is_object())?;
    let tool = root.get(rule.named("toolField")?.as_text()?)?;
    if !list_includes(rule.named("tools"), Some(tool)) {
        return None;
    }
    let conditions = |name: &str| rule.named(name).and_then(Json::as_list).unwrap_or_default();
    if !conditions("when")
        .iter()
        .all(|condition| condition_holds(root, condition))
        || conditions("unless")
            .iter()
            .any(|condition| condition_holds(root, condition))
    {
        return None;
    }
    Some(BackgroundCall {
        tool: tool.as_text()?.to_vec(),
        id: id_from_sources(root, rule.named("idSources"))?,
    })
}

/// Whether `command` carries the flag that says the command holds no task.
fn carries(command: Option<&Json>, flag: Option<&Json>) -> bool {
    match (
        command.and_then(Json::as_text),
        flag.and_then(Json::as_text),
    ) {
        (Some(command), Some(flag)) => !flag.is_empty() && includes(command, flag),
        _ => false,
    }
}

/// `commandCarries(root, rule.commandPath, rule.optOutFlag)`
pub(super) fn command_opts_out(root: Option<&Json>, rule: &Json) -> bool {
    carries(
        value_at_path(root, rule.named("commandPath")),
        rule.named("optOutFlag"),
    )
}

/// The spec Claude's settings carry: the shell's id of a background launch.
fn legacy_launch_id(spec: &Json, context: &Json) -> Option<Units> {
    let id_fields = spec.named("idFields")?.as_list()?;
    if !list_includes(spec.named("tools"), context.at(spec.named("toolField"))) {
        return None;
    }
    let response = context
        .at(spec.named("responseField"))
        .filter(|response| response.is_object())?;
    let id = id_fields
        .iter()
        .filter_map(|field| response.at(Some(field))?.as_text())
        .find(|id| is_shell_id(id))?;
    let command = context
        .at(spec.named("inputField"))
        .and_then(|input| input.at(spec.named("commandField")));
    (!carries(command, spec.named("optOutFlag"))).then(|| id.to_vec())
}

/// `backgroundShellHintReply(encodedSpec, input)`: what the hook prints for one tool result.
///
/// Only a background launch gets an answer. A long input is a foreground command's output and never one.
#[must_use]
pub fn background_shell_hint_reply(encoded_spec: &str, input: &str) -> Option<String> {
    if is_longer_than(input, MAX_INPUT_UNITS) {
        return None;
    }
    let spec = spec::decode(encoded_spec).ok()?;
    let reply = spec.named("reply").filter(|reply| reply.is_truthy())?;
    let context = Json::parse(input).ok().filter(Json::is_object)?;
    let id = match spec.named("launch").filter(|launch| launch.is_object()) {
        Some(launch) => {
            match_background_call(Some(&context), launch)
                .filter(|_| !command_opts_out(Some(&context), launch))?
                .id
        }
        None => legacy_launch_id(&spec, &context)?,
    };
    let placeholder = units(SHELL_ID_PLACEHOLDER);
    Some(map_texts(reply, &|text| replace_all(text, &placeholder, &id).into()).stringify())
}
