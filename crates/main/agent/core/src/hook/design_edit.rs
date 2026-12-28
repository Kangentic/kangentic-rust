//! `design-edit-bridge.js`: refuses a Design agent's edit outside its drawing folder and the temp folder.
//!
//! It fails closed. A call it cannot read is refused, and so is one whose spec it cannot read.
//!
//! The check is on the path as written, with `..` resolved, never on links. It keeps a note from talking the
//! agent into editing code. It is not a sandbox, and a shell command passes it.

use kangentic_agent_common::Platform;

use super::json::{Json, plain_text};
use super::{is_longer_than, spec};

/// A drawing arrives whole, its pictures inlined, so this is far over the other hooks' limit.
pub(super) const MAX_DRAWING_UNITS: usize = 64 * 1024 * 1024;

/// Why a call is refused when the hook could not check it.
pub(super) const UNCHECKED_TEXT: &str = "Kangentic could not check this edit, so it was refused. You only draw: write in your drawing folder.";

/// The refusal for a spec it cannot read, in the shape both Claude Code and Droid take.
fn unreadable_spec_reply() -> String {
    serde_json::json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": UNCHECKED_TEXT,
        },
    })
    .to_string()
}

/// Whether a resolved path is inside the folder, and is not the folder itself.
fn is_inside(style: Platform, folder: &str, resolved: &str) -> bool {
    let relative = style.relative(folder, resolved);
    !relative.is_empty()
        && relative != ".."
        && !relative.starts_with(&format!("..{}", style.separator()))
        && !style.is_absolute(&relative)
}

/// Whether the call may run: a tool nobody watches, or a file inside a listed folder. `None` is a call the
/// original cannot read, and it refuses that one too.
fn may_run(spec: &Json, input: &str) -> Option<bool> {
    let context = Json::parse(input).ok().filter(Json::is_object)?;
    let tool = context.at(spec.named("toolField"))?.as_text()?;
    let tools = spec.named("tools").filter(|tools| **tools != Json::Null)?;
    let Some(path_field) = tools.get(tool) else {
        return Some(true);
    };
    let tool_input = context
        .at(spec.named("inputField"))
        .filter(|input| input.is_object())?;
    let file = plain_text(tool_input.at(Some(path_field))?.as_text()?);
    if file.is_empty() {
        return None;
    }
    // The CLI's own way to write a path, whatever this computer is.
    let style = match spec.named("pathStyle").and_then(Json::as_text) {
        Some(style) if plain_text(style) == "win32" => Platform::Windows,
        _ => Platform::Linux,
    };
    let working_directory = context
        .at(spec.named("cwdField"))
        .and_then(Json::as_text)
        .map(plain_text)
        .unwrap_or_default();
    if !style.is_absolute(&file) && !style.is_absolute(&working_directory) {
        return None;
    }
    let resolved = style.resolve(&[&working_directory, &file]);
    let folders = spec.named("folders")?.as_list()?;
    let mut folders = folders
        .iter()
        .filter_map(Json::as_text)
        .filter(|folder| !folder.is_empty());
    Some(folders.any(|folder| is_inside(style, &plain_text(folder), &resolved)))
}

/// `designEditReply(encodedSpec, input)`: what the hook prints for one tool call, or `None` to let it run.
///
/// An `input` of `None` is one that was too long to keep.
#[must_use]
pub fn design_edit_reply(encoded_spec: &str, input: Option<&str>) -> Option<String> {
    let spec = spec::decode(encoded_spec).ok();
    let reply = spec
        .as_ref()
        .and_then(|spec| Some((spec, spec.named("reply")?)));
    let Some((spec, reply)) = reply.filter(|(_, reply)| reply.is_truthy()) else {
        return Some(unreadable_spec_reply());
    };
    let input = input.filter(|input| !is_longer_than(input, MAX_DRAWING_UNITS));
    let runs = input
        .and_then(|input| may_run(spec, input))
        .unwrap_or(false);
    (!runs).then(|| reply.stringify())
}
