//! `browser-policy-bridge.js`: refuses another browser's tool while the Agent Browser is on, and says what to use.
//!
//! The switch is read from the settings file on every call, so turning the Agent Browser off frees a running
//! session at once. Whatever goes wrong, the hook prints nothing and the call runs.

use std::io;

use kangentic_agent_common::files::is_not_found;

use super::json::{Json, find, includes, map_texts, plain_text, replace_all, units};
use super::{MAX_INPUT_UNITS, is_longer_than, spec};

// The same two values as `BROWSER_POLICY_TOOL_PLACEHOLDER` and the name of our own server.
const TOOL_PLACEHOLDER: &str = "{{tool}}";
const KANGENTIC_SERVER: &str = "kangentic";

/// Whether the spec names this tool's server, exactly or by a part of its name.
///
/// A listed server is compared with the whole tool name, since its own name may hold the separator.
fn is_denied(tool: &[u16], spec: &Json) -> Option<bool> {
    let rest = tool.strip_prefix(spec.named("toolPrefix")?.as_text()?)?;
    let separator = spec
        .named("serverSeparator")?
        .as_text()
        .filter(|text| !text.is_empty())?;
    let server = &rest[..find(rest, separator, 0).filter(|end| *end > 0)?];
    if server == units(KANGENTIC_SERVER) {
        return Some(false);
    }
    let texts = |name: &str| {
        let items = spec.named(name).and_then(Json::as_list).unwrap_or_default();
        items
            .iter()
            .filter_map(Json::as_text)
            .filter(|text| !text.is_empty())
    };
    let is_listed = texts("servers").any(|listed| {
        rest.strip_prefix(listed)
            .is_some_and(|after| after.starts_with(separator))
    });
    let lowered = units(&plain_text(server).to_lowercase());
    Some(is_listed || texts("serverTokens").any(|token| includes(&lowered, token)))
}

/// The switch, read now. `None` when the file cannot be read: a wrong refusal leaves an agent with no browser.
fn read_enabled(spec: &Json, read_config: impl FnOnce(&str) -> io::Result<String>) -> Option<bool> {
    let default = spec.named("enabledDefault") == Some(&Json::Bool(true));
    let text = match read_config(&plain_text(spec.named("configPath")?.as_text()?)) {
        Ok(text) => text,
        // A computer that never saved a setting has no file.
        Err(error) if is_not_found(&error) => return Some(default),
        Err(_) => return None,
    };
    let config = Json::parse(&text).ok()?;
    let path = spec
        .named("enabledPath")
        .and_then(Json::as_list)
        .unwrap_or_default();
    let value = path.iter().try_fold(&config, |value, segment| {
        value.is_object().then(|| value.at(Some(segment)))?
    });
    Some(match value {
        Some(Json::Bool(value)) => *value,
        _ => default,
    })
}

/// `browserPolicyReply(encodedSpec, input, readConfigText)`: what the hook prints for one tool call.
#[must_use]
pub fn browser_policy_reply(
    encoded_spec: &str,
    input: &str,
    read_config: impl FnOnce(&str) -> io::Result<String>,
) -> Option<String> {
    if is_longer_than(input, MAX_INPUT_UNITS) {
        return None;
    }
    let spec = spec::decode(encoded_spec).ok()?;
    let reply = spec.named("reply").filter(|reply| reply.is_truthy())?;
    let context = Json::parse(input).ok()?;
    let tool = context
        .get(spec.named("toolField")?.as_text()?)?
        .as_text()?;
    if !is_denied(tool, &spec)? || !read_enabled(&spec, read_config)? {
        return None;
    }
    let placeholder = units(TOOL_PLACEHOLDER);
    Some(map_texts(reply, &|text| replace_all(text, &placeholder, tool).into()).stringify())
}
