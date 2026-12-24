//! What the recordings of more than one adapter have in common.

use std::collections::BTreeMap;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::hook_utils::{AgentHook, HookScript, HookShell};
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_agents_gemini_grok::SpawnCommandOptions;
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{PermissionMode, TranscriptPageDirection};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::computer::{Computer, HOOK_PROGRAM};

/// `Partial<SpawnCommandOptions>`
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Launch {
    agent_path: Option<String>,
    cwd: String,
    permission_mode: PermissionMode,
    model: Option<String>,
    effort: Option<String>,
    session_id: Option<String>,
    resume: bool,
    non_interactive: bool,
    prompt: Option<String>,
    shell: Option<String>,
    status_output_path: Option<String>,
    events_output_path: Option<String>,
    capture_prompt_text: bool,
    pty_session_id: Option<String>,
    mcp_server_enabled: Option<bool>,
    mcp_server_url: Option<String>,
    mcp_server_token: Option<String>,
    project_root: Option<String>,
    readable_directories: Vec<String>,
    account: Option<Account>,
}

#[derive(Deserialize)]
struct Account {
    kind: String,
}

impl Default for Launch {
    fn default() -> Self {
        Self {
            agent_path: None,
            cwd: "/p".to_owned(),
            permission_mode: PermissionMode::Default,
            model: None,
            effort: None,
            session_id: None,
            resume: false,
            non_interactive: false,
            prompt: None,
            shell: None,
            status_output_path: None,
            events_output_path: None,
            capture_prompt_text: false,
            pty_session_id: None,
            mcp_server_enabled: None,
            mcp_server_url: None,
            mcp_server_token: None,
            project_root: None,
            readable_directories: Vec::new(),
            account: None,
        }
    }
}

impl Launch {
    /// What the recording launches, with the rest as it is there.
    pub fn options(self, agent_path: &str) -> SpawnCommandOptions {
        SpawnCommandOptions {
            agent_path: self.agent_path.unwrap_or_else(|| agent_path.to_owned()),
            cwd: self.cwd,
            permission_mode: self.permission_mode,
            model: self.model,
            effort: self.effort,
            session_id: self.session_id,
            resume: self.resume,
            non_interactive: self.non_interactive,
            prompt: self.prompt,
            shell: self.shell,
            status_output_path: self.status_output_path,
            events_output_path: self.events_output_path,
            capture_prompt_text: self.capture_prompt_text,
            pty_session_id: self.pty_session_id,
            mcp_server_enabled: self.mcp_server_enabled,
            mcp_server_url: self.mcp_server_url,
            mcp_server_token: self.mcp_server_token,
            cli_target: None,
            project_root: self.project_root,
            readable_directories: self.readable_directories,
            has_account_folder: self.account.is_some_and(|account| account.kind == "folder"),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageRequest {
    direction: TranscriptPageDirection,
    cursor: Option<String>,
    position: Option<u64>,
    max_bytes: u64,
}

/// The answer to each request an argument holds, for the conversation `c-1`.
pub fn pages_of(
    case: &Case,
    index: usize,
    read: impl Fn(&TranscriptPageReadRequest) -> TranscriptPageRead,
) -> Vec<Value> {
    let answer = |asked: PageRequest| {
        page_json(read(&TranscriptPageReadRequest {
            direction: asked.direction,
            cursor: asked.cursor,
            position: asked.position,
            until_position: None,
            max_bytes: asked.max_bytes,
            source_token: None,
            probe: false,
        }))
    };
    let requests: Vec<PageRequest> = case.argument(index);
    requests.into_iter().map(answer).collect()
}

fn page_json(read: TranscriptPageRead) -> Value {
    match read {
        TranscriptPageRead::Reset => json!({ "status": "reset" }),
        TranscriptPageRead::Unavailable(reason) => json!({ "status": "unavailable", "reason": reason }),
        TranscriptPageRead::Page(page) => {
            let mut page = serde_json::to_value(page.of_conversation("c-1".to_owned())).unwrap();
            page.as_object_mut().unwrap().shift_remove("conversationId");
            json!({ "status": "ok", "page": page })
        }
    }
}

/// A text as `hooked` of `record/hook-programs.ts` leaves it: `<script>` where a hook starts the app's program.
pub fn without_programs(text: &str, platform: Platform) -> String {
    let hook = AgentHook::new(HOOK_PROGRAM, platform);
    let mut text = text.to_owned();
    for script in [
        HookScript::Event,
        HookScript::Status,
        HookScript::BackgroundShellHint,
    ] {
        for shell in [HookShell::ShOrPowerShell, HookShell::Cmd, HookShell::BareTokens] {
            let start = hook.command(shell, script, &[]).unwrap();
            let in_json = json!(start).to_string();
            let word = format!("<{}>", script.as_str());
            let in_json = &in_json[1..in_json.len() - 1];
            text = text.replace(in_json, &word).replace(&start, &word);
        }
    }
    text
}

/// The files that are left, in the same form.
pub fn files_without_programs(computer: &Computer) -> BTreeMap<String, String> {
    let files = computer.disk.files().into_iter();
    files
        .map(|(path, text)| (path, without_programs(&text, computer.platform)))
        .collect()
}
