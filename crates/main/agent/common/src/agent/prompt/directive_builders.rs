//! `directive-builders.ts`: what the event bridge does with a hook's payload, as arguments of its command.
//!
//! Each is `<kind>:<base64 of its JSON>`, one bare token for every shell.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use kangentic_shared_domain::agent::{BackgroundCallMatch, BackgroundLaunchMatch};
use kangentic_shared_types::{AgentTool, EventType, Number, PermissionWaitKind};

use crate::agent::hooks::hook_utils::encode_hook_spec;

/// `BACKGROUND_HOLD_ID`: the one shell that stands for all of an agent's background work. The activity engine
/// owns it.
const BACKGROUND_HOLD_ID: &str = "background-work";

/// A directive that would do nothing, which is a mistake in an adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct DirectiveError(&'static str);

/// A directive, or why it cannot be one.
pub type Directive = Result<String, DirectiveError>;

fn encode(kind: &str, payload: &impl Serialize) -> String {
    format!("{kind}:{}", encode_hook_spec(payload))
}

fn has<T>(values: &[T], otherwise: &'static str) -> Result<(), DirectiveError> {
    if values.is_empty() {
        Err(DirectiveError(otherwise))
    } else {
        Ok(())
    }
}

/// The payload with each option that says something.
fn with_options(mut payload: Value, options: &[(&str, Option<&str>)]) -> Value {
    for (key, option) in options {
        if let Some(text) = option.filter(|text| !text.is_empty()) {
            payload[key] = text.into();
        }
    }
    payload
}

/// `extractTool(field)`
#[must_use]
pub fn extract_tool(field: &str) -> String {
    encode("extractTool", &json!({ "field": field }))
}

/// `extractToolPath(pathSegments)`
///
/// # Errors
/// When the path is empty.
pub fn extract_tool_path(path_segments: &[&str]) -> Directive {
    has(
        path_segments,
        "extractToolPath requires at least one segment",
    )?;
    Ok(encode("extractToolPath", &json!({ "path": path_segments })))
}

/// `extractDetailPath(parents, fields)`
///
/// # Errors
/// When one of the lists is empty.
pub fn extract_detail_path(parents: &[&str], fields: &[&str]) -> Directive {
    has(
        parents,
        "extractDetailPath requires at least one parent segment",
    )?;
    has(fields, "extractDetailPath requires at least one field")?;
    let payload = json!({ "parents": parents, "fields": fields });
    Ok(encode("extractDetailPath", &payload))
}

/// `captureHookContext()`
#[must_use]
pub fn capture_hook_context() -> String {
    encode("captureHookContext", &json!({}))
}

/// `captureHookContextFields(fields)`
///
/// # Errors
/// When there is no field.
pub fn capture_hook_context_fields(fields: &[&str]) -> Directive {
    has(
        fields,
        "captureHookContextFields requires at least one field",
    )?;
    Ok(encode(
        "captureHookContextFields",
        &json!({ "fields": fields }),
    ))
}

/// `extractToolId(fields, { nested })`
///
/// # Errors
/// When there is no field.
pub fn extract_tool_id(fields: &[&str], nested: Option<&str>) -> Directive {
    has(fields, "extractToolId requires at least one field")?;
    let payload = with_options(json!({ "fields": fields }), &[("nested", nested)]);
    Ok(encode("extractToolId", &payload))
}

/// `extractSubagentId(fields)`
///
/// # Errors
/// When there is no field.
pub fn extract_subagent_id(fields: &[&str]) -> Directive {
    has(fields, "extractSubagentId requires at least one field")?;
    Ok(encode("extractSubagentId", &json!({ "fields": fields })))
}

/// `extractPlanMode(field, planValues, { unlessField })`
///
/// # Errors
/// When there is no value that means plan mode.
pub fn extract_plan_mode(
    field: &str,
    plan_values: &[&str],
    unless_field: Option<&str>,
) -> Directive {
    has(
        plan_values,
        "extractPlanMode requires at least one plan value",
    )?;
    let payload = json!({ "field": field, "planValues": plan_values });
    let payload = with_options(payload, &[("unlessField", unless_field)]);
    Ok(encode("extractPlanMode", &payload))
}

/// `extractDetail(fields, { nested, whenTool })`
///
/// # Errors
/// When there is no field.
pub fn extract_detail(fields: &[&str], nested: Option<&str>, when_tool: Option<&str>) -> Directive {
    has(fields, "extractDetail requires at least one field")?;
    let payload = with_options(
        json!({ "fields": fields }),
        &[("nested", nested), ("whenTool", when_tool)],
    );
    let kind = if payload.get("whenTool").is_some() {
        "extractDetailWhenTool"
    } else {
        "extractDetail"
    };
    Ok(encode(kind, &payload))
}

/// `extractHolderTimeout(field, { whenTool, nested, unlessField })`
#[must_use]
pub fn extract_holder_timeout(
    field: &str,
    when_tool: &str,
    nested: Option<&str>,
    unless_field: Option<&str>,
) -> String {
    let payload = with_options(
        json!({ "field": field, "whenTool": when_tool }),
        &[("nested", nested), ("unlessField", unless_field)],
    );
    encode("extractHolderTimeout", &payload)
}

/// `extractShellOutputPath(field, { nested })`: the file the agent says a background command writes to. Only a named
/// `background_shell_start` is asked for it, so the field's name has to be one the agent uses for nothing else.
#[must_use]
pub fn extract_shell_output_path(field: &str, nested: Option<&str>) -> String {
    let payload = with_options(json!({ "field": field }), &[("nested", nested)]);
    encode("extractShellOutputPath", &payload)
}

/// `ToolUrlsSpec`
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolUrlsSpec {
    pub tool_field: String,
    pub tools: Vec<String>,
    /// Where the result holds its links.
    pub response_path: Vec<String>,
    /// Where the input says what the call does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action_path: Option<Vec<String>>,
    /// The values there that publish.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<String>>,
    /// A call with nothing there publishes too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_no_action: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_path: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<Number>,
}

/// `extractToolUrls(spec)`
///
/// # Errors
/// When it names no tool, or no place for the links.
pub fn extract_tool_urls(spec: &ToolUrlsSpec) -> Directive {
    has(&spec.tools, "extractToolUrls requires at least one tool")?;
    has(
        &spec.response_path,
        "extractToolUrls requires a response path",
    )?;
    Ok(encode("extractToolUrls", spec))
}

/// `setDetail(value)`
#[must_use]
pub fn set_detail(value: &str) -> String {
    encode("setDetail", &json!({ "value": value }))
}

/// `TypeWhenRule`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeWhenRule {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when_tool: Option<String>,
    /// A parent and the field in it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nested: Option<(String, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    pub equals: String,
    pub to: EventType,
}

/// `setTypeWhen(rule)`
///
/// # Errors
/// When the rule has both `nested` and `field`, of which the hook reads only the first.
pub fn set_type_when(rule: &TypeWhenRule) -> Directive {
    if rule.nested.is_some() && rule.field.is_some() {
        return Err(DirectiveError(
            "setTypeWhen: `nested` and `field` are mutually exclusive",
        ));
    }
    Ok(encode("setTypeWhen", rule))
}

/// `ToolWhenRule`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolWhenRule {
    pub when_tool: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_field: Option<String>,
    pub nested: (String, String),
    pub starts_with: String,
    pub to: AgentTool,
}

/// `setToolWhen(rule)`
#[must_use]
pub fn set_tool_when(rule: &ToolWhenRule) -> String {
    encode("setToolWhen", rule)
}

/// `markSubagentLaunch(tools)`
///
/// # Errors
/// When there is no tool.
pub fn mark_subagent_launch(tools: &[&str]) -> Directive {
    has(tools, "markSubagentLaunch requires at least one tool")?;
    Ok(encode("markSubagentLaunch", &json!({ "tools": tools })))
}

/// `markCommandDetail(rule)`: the detail of a `background_shell_start` of this tool is its command, and not a
/// shell's id, when it is the text at `nested`. It reads the detail and the type, so it comes after what sets them.
#[must_use]
pub fn mark_command_detail(when_tool: &str, nested: (&str, &str)) -> String {
    let payload = json!({ "whenTool": when_tool, "nested": nested });
    encode("markCommandDetail", &payload)
}

/// `setTypeWhenDetailContains(contains, to)`
#[must_use]
pub fn set_type_when_detail_contains(contains: &str, to: EventType) -> String {
    let payload = json!({ "contains": contains, "to": to });
    encode("setTypeWhenDetailContains", &payload)
}

/// `setTypeWhenDetailMatches(pattern, to)`. The hook reads the pattern as JavaScript does.
#[must_use]
pub fn set_type_when_detail_matches(pattern: &str, to: EventType) -> String {
    let payload = json!({ "pattern": pattern, "to": to });
    encode("setTypeWhenDetailMatches", &payload)
}

/// `extractDetailPattern(field, pattern)`
#[must_use]
pub fn extract_detail_pattern(field: &str, pattern: &str) -> String {
    let payload = json!({ "field": field, "pattern": pattern });
    encode("extractDetailPattern", &payload)
}

/// `emitOnlyWhenDetailMatches(pattern)`
#[must_use]
pub fn emit_only_when_detail_matches(pattern: &str) -> String {
    encode("emitOnlyWhenDetailMatches", &json!({ "pattern": pattern }))
}

/// `BackgroundLaunchDirective`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundLaunchDirective {
    #[serde(flatten)]
    pub launch: BackgroundLaunchMatch,
    /// The words in a command that say it holds nothing.
    pub opt_out_flag: String,
}

/// `appendBackgroundLaunch(match)`
#[must_use]
pub fn append_background_launch(launch: &BackgroundLaunchDirective) -> String {
    encode("appendBackgroundLaunch", launch)
}

/// `appendBackgroundStop(match)`
#[must_use]
pub fn append_background_stop(stop: &BackgroundCallMatch) -> String {
    encode("appendBackgroundStop", stop)
}

/// `appendBackgroundHold({ path, expiresAfterMs })`
///
/// # Errors
/// When the path is empty, or the time is not a number above zero.
pub fn append_background_hold(path: &[&str], expires_after_ms: f64) -> Directive {
    has(path, "appendBackgroundHold requires a non-empty path")?;
    if !expires_after_ms.is_finite() || expires_after_ms <= 0.0 {
        return Err(DirectiveError(
            "appendBackgroundHold requires a positive expiresAfterMs",
        ));
    }
    let payload =
        json!({ "path": path, "holdId": BACKGROUND_HOLD_ID, "expiresAfterMs": expires_after_ms });
    Ok(encode("appendBackgroundHold", &payload))
}

/// `dropWhenFieldsDiffer(field, otherField)`
#[must_use]
pub fn drop_when_fields_differ(field: &str, other_field: &str) -> String {
    let payload = json!({ "field": field, "otherField": other_field });
    encode("dropWhenFieldsDiffer", &payload)
}

/// `setWaitKind(kind)`
#[must_use]
pub fn set_wait_kind(kind: PermissionWaitKind) -> String {
    encode("setWaitKind", &json!({ "kind": kind }))
}

/// `WaitKindWhenRule`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WaitKindWhenRule {
    pub path: Vec<String>,
    pub equals: String,
    pub to: PermissionWaitKind,
}

/// `setWaitKindWhen(rule)`
///
/// # Errors
/// When the path is empty.
pub fn set_wait_kind_when(rule: &WaitKindWhenRule) -> Directive {
    has(&rule.path, "setWaitKindWhen requires a non-empty path")?;
    Ok(encode("setWaitKindWhen", rule))
}

/// `PermissionWaitForToolRule`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionWaitForToolRule {
    pub tool_path: Vec<String>,
    pub tool: String,
    pub wait_kind: PermissionWaitKind,
}

/// `appendPermissionWaitForTool(rule)`
///
/// # Errors
/// When the path is empty.
pub fn append_permission_wait_for_tool(rule: &PermissionWaitForToolRule) -> Directive {
    has(
        &rule.tool_path,
        "appendPermissionWaitForTool requires a non-empty toolPath",
    )?;
    Ok(encode("appendPermissionWaitForTool", rule))
}

/// `replyJson(reply)`: the hook's answer on its output.
#[must_use]
pub fn reply_json(reply: &Value) -> String {
    encode("replyJson", &json!({ "reply": reply }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::{Case, load};

    /// The call the recording names, with its arguments.
    fn build(case: &Case) -> Directive {
        let text = |index: usize| case.argument::<String>(index);
        let lists: Vec<Vec<String>> = (1..=2)
            .map(|index| match case.argument::<Value>(index) {
                Value::Array(_) => case.argument(index),
                _ => Vec::new(),
            })
            .collect();
        let list = |index: usize| {
            lists[index - 1]
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
        };
        let option = |index: usize, key: &str| -> Option<String> {
            Some(case.argument::<Value>(index).get(key)?.as_str()?.to_owned())
        };
        let event = |index: usize| case.argument::<EventType>(index);
        match text(0).as_str() {
            "extractTool" => Ok(extract_tool(&text(1))),
            "extractToolPath" => extract_tool_path(&list(1)),
            "extractDetailPath" => extract_detail_path(&list(1), &list(2)),
            "captureHookContext" => Ok(capture_hook_context()),
            "captureHookContextFields" => capture_hook_context_fields(&list(1)),
            "extractToolId" => extract_tool_id(&list(1), option(2, "nested").as_deref()),
            "extractSubagentId" => extract_subagent_id(&list(1)),
            "extractPlanMode" => {
                extract_plan_mode(&text(1), &list(2), option(3, "unlessField").as_deref())
            }
            "extractDetail" => extract_detail(
                &list(1),
                option(2, "nested").as_deref(),
                option(2, "whenTool").as_deref(),
            ),
            "extractHolderTimeout" => Ok(extract_holder_timeout(
                &text(1),
                &option(2, "whenTool").unwrap(),
                option(2, "nested").as_deref(),
                option(2, "unlessField").as_deref(),
            )),
            "extractShellOutputPath" => Ok(extract_shell_output_path(
                &text(1),
                option(2, "nested").as_deref(),
            )),
            "extractToolUrls" => extract_tool_urls(&case.argument(1)),
            "setDetail" => Ok(set_detail(&text(1))),
            "setTypeWhen" => set_type_when(&case.argument(1)),
            "setToolWhen" => Ok(set_tool_when(&case.argument(1))),
            "markSubagentLaunch" => mark_subagent_launch(&list(1)),
            "markCommandDetail" => {
                let rule: Value = case.argument(1);
                let part = |index: usize| rule["nested"][index].as_str().unwrap();
                let when_tool = rule["whenTool"].as_str().unwrap();
                Ok(mark_command_detail(when_tool, (part(0), part(1))))
            }
            "setTypeWhenDetailContains" => Ok(set_type_when_detail_contains(&text(1), event(2))),
            "setTypeWhenDetailMatches" => Ok(set_type_when_detail_matches(&text(1), event(2))),
            "extractDetailPattern" => Ok(extract_detail_pattern(&text(1), &text(2))),
            "emitOnlyWhenDetailMatches" => Ok(emit_only_when_detail_matches(&text(1))),
            "appendBackgroundLaunch" => Ok(append_background_launch(&case.argument(1))),
            "appendBackgroundStop" => Ok(append_background_stop(&case.argument(1))),
            "appendBackgroundHold" => {
                let rule: Value = case.argument(1);
                let path: Vec<String> = serde_json::from_value(rule["path"].clone()).unwrap();
                let path: Vec<&str> = path.iter().map(String::as_str).collect();
                append_background_hold(&path, rule["expiresAfterMs"].as_f64().unwrap())
            }
            "dropWhenFieldsDiffer" => Ok(drop_when_fields_differ(&text(1), &text(2))),
            "setWaitKind" => Ok(set_wait_kind(case.argument(1))),
            "setWaitKindWhen" => set_wait_kind_when(&case.argument(1)),
            "appendPermissionWaitForTool" => append_permission_wait_for_tool(&case.argument(1)),
            "replyJson" => Ok(reply_json(&case.argument(1))),
            other => unreachable!("{other} has no port"),
        }
    }

    #[test]
    fn writes_each_directive_as_the_original() {
        for fixture in ["directives", "newer/directives"] {
            for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
                case.assert_result(&build(&case));
            }
        }
    }

    #[test]
    fn refuses_a_time_that_is_no_number() {
        assert!(append_background_hold(&["a"], f64::NAN).is_err());
        assert!(append_background_hold(&["a"], f64::INFINITY).is_err());
    }
}
