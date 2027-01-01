//! `hook-manager.ts`: the hooks a Codex session is started with.
//!
//! They are arguments of the command, so nothing is written to the user's Codex folder. A value sits in a TOML
//! text in single quotes and reaches Codex through the user's shell, so a hook's command has no quotes.

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::hooks::hook_utils::{
    AgentHook, EVENTS_PATH_FROM_ENVIRONMENT, HookScript, safely_update_settings_file,
};
use kangentic_agent_common::agent::prompt::directive_builders::{
    Directive, PermissionWaitForToolRule, append_permission_wait_for_tool,
    capture_hook_context_fields, extract_detail, extract_subagent_id, extract_tool,
    extract_tool_id, set_detail, set_wait_kind,
};
use kangentic_agent_common::files::is_not_found;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    EventType, PermissionWaitKind, SessionIdHookLoadEvidence, SessionIdHookLoadPhase,
    StoredCliTarget,
};
use serde::Serialize;
use serde_json::Value;

use crate::Machine;
use crate::shared::filled;

/// The script a Codex in a distro or on a host runs, in the `.kangentic` of its folder.
pub const CODEX_WSL_HOOK_COPY_NAME: &str = "codex-wsl-hook.sh";

/// The hook program's copy in the `.kangentic` of the folder a session runs in. The original has a script there.
#[must_use]
pub const fn codex_hook_copy_name(platform: Platform) -> &'static str {
    if platform.is_windows() {
        "codex-event-bridge.exe"
    } else {
        "codex-event-bridge"
    }
}

/// Codex hashes a hook with its timeout, and takes 600 when there is none.
const HOOK_TIMEOUT_SECONDS: u32 = 10;
/// Codex allows this hook no more, and warns.
const SESSION_END_TIMEOUT_SECONDS: u32 = 3;

/// The tool Codex asks a question with. No permission request comes with it.
pub const CODEX_QUESTION_TOOL: &str = "request_user_input";

/// `CodexHookRunner`: what runs the hooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodexHookRunner {
    /// The copy of the hook program, for a Codex on this computer. The original's `node`.
    Program,
    /// The script, for one in a distro or on a host.
    Wsl,
}

/// `CodexHookSet`: which hooks a session has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CodexHookSet {
    /// With those of sub-agents and the end of a session, which an older Codex may not know.
    Extended,
    #[default]
    Base,
}

impl CodexHookSet {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Extended => "extended",
            Self::Base => "base",
        }
    }
}

/// `CodexHookDefinition`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexHookDefinition {
    /// What Codex lists for it.
    pub command: String,
    pub timeout_seconds: u32,
    /// The `-c` value that registers it.
    #[serde(rename = "override")]
    pub config_override: String,
}

#[expect(
    clippy::expect_used,
    reason = "a directive is refused only when its list is empty, and none here is"
)]
fn made(directive: Directive) -> String {
    directive.expect("a directive with something in it")
}

/// How a hook's command starts. A hook runs in the session's folder, and the relative path is the same in every
/// session, so what Codex trusts once it trusts in all of them. On Windows Codex runs it in PowerShell, or in cmd
/// when there is none. Both start a relative path that has a backslash, and cmd none with a slash.
fn command_head(runner: CodexHookRunner, platform: Platform) -> String {
    match runner {
        CodexHookRunner::Wsl => format!("sh .kangentic/{CODEX_WSL_HOOK_COPY_NAME} event"),
        CodexHookRunner::Program => {
            let separator = platform.separator();
            let name = codex_hook_copy_name(platform);
            let script = HookScript::Event.as_str();
            format!(".kangentic{separator}{name} {script} {EVENTS_PATH_FROM_ENVIRONMENT}")
        }
    }
}

/// `codexHookDefinitions(runner, hookSet)`: the hooks, the same for every session.
#[must_use]
pub fn codex_hook_definitions(
    platform: Platform,
    runner: CodexHookRunner,
    hook_set: CodexHookSet,
) -> Vec<CodexHookDefinition> {
    let head = command_head(runner, platform);
    let hook = |event: &str, event_type: EventType, directives: &[String]| {
        let command = [&[head.clone(), event_type.as_str().to_owned()], directives]
            .concat()
            .join(" ");
        let timeout_seconds = if event == "SessionEnd" {
            SESSION_END_TIMEOUT_SECONDS
        } else {
            HOOK_TIMEOUT_SECONDS
        };
        let config_override = format!(
            "hooks.{event}=[{{hooks=[{{type='command',command='{command}',timeout={timeout_seconds}}}]}}]"
        );
        CodexHookDefinition {
            command,
            timeout_seconds,
            config_override,
        }
    };
    let session_id_only = [made(capture_hook_context_fields(&["session_id"]))];
    let call = [
        extract_tool("tool_name"),
        made(extract_tool_id(&["tool_use_id"], None)),
    ];
    let mut start = call.to_vec();
    start.push(made(extract_detail(&["command"], Some("tool_input"), None)));
    // One hook reports both, because Codex runs two hooks of an event side by side.
    start.push(made(append_permission_wait_for_tool(
        &PermissionWaitForToolRule {
            tool_path: vec!["tool_name".to_owned()],
            tool: CODEX_QUESTION_TOOL.to_owned(),
            wait_kind: PermissionWaitKind::Question,
        },
    )));
    let approval = [
        set_detail("permission"),
        extract_tool("tool_name"),
        set_wait_kind(PermissionWaitKind::Approval),
    ];
    let mut hooks = vec![
        hook("SessionStart", EventType::SessionStart, &[]),
        hook("UserPromptSubmit", EventType::Prompt, &session_id_only),
        hook("PreToolUse", EventType::ToolStart, &start),
        hook("PostToolUse", EventType::ToolEnd, &call),
        hook("PermissionRequest", EventType::Idle, &approval),
        hook("Stop", EventType::Idle, &session_id_only),
        hook("PreCompact", EventType::Compact, &[]),
    ];
    if hook_set == CodexHookSet::Extended {
        let agent = [
            made(extract_detail(&["agent_type"], None, None)),
            made(extract_subagent_id(&["agent_id"])),
        ];
        hooks.push(hook("SubagentStart", EventType::SubagentStart, &agent));
        hooks.push(hook("SubagentStop", EventType::SubagentStop, &agent));
        hooks.push(hook("SessionEnd", EventType::SessionEnd, &[]));
    }
    hooks
}

/// `buildCodexHookOverrides(runner, hookSet, { approvalWait })`: the `-c` values that register the hooks. Without
/// `approval_wait`, the one for a permission request is left out: Codex runs it before its own reviewer decides,
/// so a card would wait for an answer nobody can give.
#[must_use]
pub fn build_codex_hook_overrides(
    platform: Platform,
    runner: CodexHookRunner,
    hook_set: CodexHookSet,
    approval_wait: bool,
) -> Vec<String> {
    let definitions = codex_hook_definitions(platform, runner, hook_set).into_iter();
    let mut overrides: Vec<String> = definitions
        .map(|definition| definition.config_override)
        .collect();
    if !approval_wait {
        overrides.retain(|value| !value.starts_with("hooks.PermissionRequest="));
    }
    overrides
}

/// `CodexHookTrustEntry`: one hook as Codex names it, and its hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct CodexHookTrustEntry {
    pub key: String,
    pub hash: String,
}

/// Whether the single quotes around a text and the shell carry it as it is.
pub(super) fn is_safe_literal(key: &str) -> bool {
    !key.is_empty() && !key.contains(['\'', '"', '%', '`', '$', '\r', '\n'])
}

fn is_hash(hash: &str) -> bool {
    hash.strip_prefix("sha256:").is_some_and(|digits| {
        digits.len() == 64
            && digits
                .bytes()
                .all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// `codexHookStateOverride(entries)`: the `-c` value that marks the hooks as trusted for this one process.
#[must_use]
pub fn codex_hook_state_override(entries: &[CodexHookTrustEntry]) -> Option<String> {
    let is_written =
        |entry: &CodexHookTrustEntry| is_safe_literal(&entry.key) && is_hash(&entry.hash);
    if entries.is_empty() || !entries.iter().all(is_written) {
        return None;
    }
    let states = entries
        .iter()
        .map(|entry| format!("'{}'={{trusted_hash='{}'}}", entry.key, entry.hash));
    Some(format!(
        "hooks.state={{{}}}",
        states.collect::<Vec<_>>().join(",")
    ))
}

/// `CodexHookLoadQuestion`
#[derive(Debug, Clone)]
pub struct CodexHookLoadQuestion<'a> {
    /// The folder the session was started for.
    pub cwd: &'a str,
    pub events_output_path: Option<&'a str>,
    pub cli_target: Option<&'a StoredCliTarget>,
    pub phase: SessionIdHookLoadPhase,
}

/// `readCodexHookLoadEvidence(question)`: what the hooks of a session left on the disk. Reads the disk.
#[must_use]
pub fn read_codex_hook_load_evidence(
    machine: &Machine,
    question: &CodexHookLoadQuestion<'_>,
) -> SessionIdHookLoadEvidence {
    use SessionIdHookLoadEvidence as Evidence;
    let is_on_host = matches!(
        question.cli_target,
        Some(StoredCliTarget::StoredSshCliTarget(_))
    );
    let Some(events_path) = filled(question.events_output_path).filter(|_| !is_on_host) else {
        return Evidence::Unknown;
    };
    match machine.disk.read_text(events_path) {
        Ok(events) if !js::trim(&events).is_empty() => return Evidence::Events,
        Err(error) if !is_not_found(&error) => return Evidence::Unknown,
        // No event yet. The files around it are looked at next.
        Ok(_) | Err(_) => {}
    }
    // At the outcome the files may be gone already, and a distro's hooks run another script.
    if question.cli_target.is_some() || question.phase == SessionIdHookLoadPhase::Outcome {
        return Evidence::Unknown;
    }
    let platform = machine.platform;
    if machine.disk.stat(&platform.dirname(events_path)).is_err() {
        return Evidence::Unknown;
    }
    let copy = platform.join(&[question.cwd, ".kangentic", codex_hook_copy_name(platform)]);
    match machine.disk.stat(&copy) {
        Ok(_) => Evidence::Setup,
        Err(error) if is_not_found(&error) => Evidence::None,
        Err(_) => Evidence::Unknown,
    }
}

/// `buildHooks(projectRoot)` and `removeHooks(directory)`: takes our entries out of a `.codex/hooks.json` that an
/// old build wrote. Codex warns about that file. Changes the disk.
pub fn remove_legacy_hooks(machine: &Machine, hook: &AgentHook, directory: &str) {
    let platform = machine.platform;
    let path = platform.join(&[directory, ".codex", "hooks.json"]);
    let without_ours = |parsed: Value| {
        let Value::Array(entries) = parsed else {
            return None;
        };
        // Bug kept: the original fails on a `null` entry, and leaves the file.
        if entries.iter().any(Value::is_null) {
            return None;
        }
        let count = entries.len();
        let command_of = |entry: &Value| {
            entry["command"]
                .as_str()
                .map(str::to_owned)
                .into_iter()
                .collect()
        };
        let kept = hook.filter_kangentic_hooks(entries, command_of);
        (kept.len() != count).then_some(Value::Array(kept))
    };
    safely_update_settings_file(
        &*machine.disk,
        platform,
        &path,
        without_ours,
        "cleanupLegacyHooks",
    );
}
