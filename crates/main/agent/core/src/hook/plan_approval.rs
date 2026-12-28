//! `plan-approval-bridge.js`: answers a CLI's plan approval prompt when the session's decision says to, and, while
//! it does, a permission prompt for a tool the project allows that the CLI's plan mode asks about anyway.
//!
//! It fails closed: whatever it cannot read prints nothing, so the CLI shows its own dialog.

use super::json::{Json, Members, first, list_includes, map_texts, same, shown, units};
use super::spec;

/// What is wrong with a call the hook was asked about. It goes to the hook's own error log.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanApprovalError {
    /// The original logs what V8 says about the text instead. Only the log shows it.
    #[error("The spec is not JSON")]
    UnreadableSpec,
    #[error("malformed spec")]
    MalformedSpec,
    #[error("stdin has no {0}")]
    NoToolInput(String),
}

/// An approval. The marker goes into the events file first, and only then is the reply printed.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanApprovalAnswer {
    pub marker: Json,
    pub reply: String,
}

fn starts_with_one_of(tool: &[u16], prefixes: Option<&Json>) -> bool {
    let prefixes = prefixes.and_then(Json::as_list).unwrap_or_default();
    prefixes
        .iter()
        .filter_map(Json::as_text)
        .any(|prefix| tool.starts_with(prefix))
}

/// Whether a call to a tool that is judged by its input only does what the spec allows.
fn input_judged_call_allowed(spec: &Json, context: &Json, tool: &Json) -> bool {
    let entries = spec
        .named("inputJudgedTools")
        .and_then(Json::as_list)
        .unwrap_or_default();
    let Some(entry) = entries
        .iter()
        .find(|entry| same(entry.named("tool"), Some(tool)))
    else {
        return false;
    };
    let Some(input) = context
        .at(entry.named("inputField"))
        .filter(|input| input.is_object())
    else {
        return false;
    };
    let action = input
        .at(entry.named("actionField"))
        .filter(|action| **action != Json::Null)
        .or_else(|| entry.named("whenMissing"));
    matches!(action, Some(Json::Text(_))) && list_includes(entry.named("allow"), action)
}

/// Whether a tool spec answers this call: named, or allowed by its input, and not excluded.
fn tool_spec_answers(spec: &Json, context: &Json, tool: &Json) -> bool {
    let Some(name) = tool.as_text() else {
        return false;
    };
    let named = |tools: &str, prefixes: &str| {
        list_includes(spec.named(tools), Some(tool))
            || starts_with_one_of(name, spec.named(prefixes))
    };
    !named("excludedTools", "excludedPrefixes")
        && (named("tools", "prefixes") || input_judged_call_allowed(spec, context, tool))
}

fn approves(decision: &Json) -> bool {
    decision.named("approve") == Some(&Json::Bool(true))
}

fn marker(now_ms: f64, kind: &str) -> Members {
    let mut marker = Members::new();
    marker.set("ts", now_ms);
    marker.set("type", kind);
    marker
}

/// A spec that names tools answers their permission prompts. Its reply is printed as it is.
fn answer_tool_prompt(
    spec: &Json,
    reply: &Json,
    context: &Json,
    read_decision: impl FnOnce() -> Json,
    now_ms: f64,
) -> Option<PlanApprovalAnswer> {
    let tool = context.at(spec.named("toolField"))?;
    let mode = context
        .at(spec.named("modeField"))
        .filter(|mode| mode.as_text().is_some());
    if !tool_spec_answers(spec, context, tool)
        || !list_includes(spec.named("modes"), mode)
        || !approves(&read_decision())
    {
        return None;
    }
    let mut marker = marker(now_ms, "tool_approval_sent");
    marker.set("tool", tool.clone());
    Some(PlanApprovalAnswer {
        marker: marker.into(),
        reply: reply.stringify(),
    })
}

/// `planApprovalAnswer({ encodedSpec, input, readDecision, now })`: what to answer one prompt with, or `None` to
/// leave it to the user.
///
/// `read_decision` gives the session's decision file, or `Null` without one. It is called only for a prompt the
/// spec names.
///
/// # Errors
/// When the spec is malformed, or the input lacks what it names.
pub fn plan_approval_answer(
    encoded_spec: &str,
    input: &str,
    read_decision: impl FnOnce() -> Json,
    now_ms: f64,
) -> Result<Option<PlanApprovalAnswer>, PlanApprovalError> {
    if encoded_spec.is_empty() {
        return Ok(None);
    }
    let spec = spec::decode(encoded_spec).map_err(|_| PlanApprovalError::UnreadableSpec)?;
    let reply = spec
        .named("reply")
        .filter(|reply| reply.is_truthy())
        .ok_or(PlanApprovalError::MalformedSpec)?;
    let Some(context) = Json::parse(input).ok().filter(Json::is_object) else {
        return Ok(None);
    };
    let is_list = |name: &str| matches!(spec.named(name), Some(Json::List(_)));
    if is_list("tools") || is_list("prefixes") || is_list("inputJudgedTools") {
        return Ok(answer_tool_prompt(
            &spec,
            reply,
            &context,
            read_decision,
            now_ms,
        ));
    }
    if !same(context.at(spec.named("toolField")), spec.named("tool")) {
        return Ok(None);
    }

    let decision = read_decision();
    let Some(mode) = decision
        .named("mode")
        .filter(|mode| approves(&decision) && mode.as_text().is_some())
    else {
        return Ok(None);
    };
    let tool_input = context
        .at(spec.named("inputField"))
        .ok_or_else(|| PlanApprovalError::NoToolInput(shown(spec.named("inputField"))))?;
    let known_mode = spec.named("modes").and_then(|modes| modes.at(Some(mode)));
    let mode = known_mode
        .filter(|mode| mode.as_text().is_some())
        .unwrap_or(mode);
    let (input_place, mode_place) = (units("{{toolInput}}"), units("{{mode}}"));
    let filled = map_texts(reply, &|text| {
        if text == input_place {
            tool_input.clone()
        } else if text == mode_place {
            mode.clone()
        } else {
            text.into()
        }
    });

    let mut marker = marker(now_ms, "plan_approval_sent");
    if let Some(detail) = decision.named("detail").and_then(Json::as_text) {
        marker.set("detail", first(detail, 200));
    }
    Ok(Some(PlanApprovalAnswer {
        marker: marker.into(),
        reply: filled.stringify(),
    }))
}
