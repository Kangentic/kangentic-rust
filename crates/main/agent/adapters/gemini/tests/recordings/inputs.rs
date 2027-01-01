//! What the recordings of more than one adapter have in common.

use std::collections::BTreeMap;

use kangentic_agent_adapters_shared::gemini_grok::{Machine, SpawnCommandOptions};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::hooks::hook_utils::{AgentHook, HookScript, HookShell};
use kangentic_agent_launch::accounts::AccountIdentity;
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{PermissionMode, TranscriptPageDirection};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::computer::{Computer, HOOK_PROGRAM, Started};
use crate::fake_disk::FakeDisk;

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
        TranscriptPageRead::Unavailable(reason) => {
            json!({ "status": "unavailable", "reason": reason })
        }
        TranscriptPageRead::Page(page) => {
            let mut page = serde_json::to_value(page.of_conversation("c-1".to_owned())).unwrap();
            page.as_object_mut().unwrap().shift_remove("conversationId");
            json!({ "status": "ok", "page": page })
        }
    }
}

/// The start of a conversation.
pub fn first_page() -> TranscriptPageReadRequest {
    TranscriptPageReadRequest {
        direction: TranscriptPageDirection::After,
        cursor: Some("j:0".to_owned()),
        position: None,
        until_position: None,
        max_bytes: 65_536,
        source_token: None,
        probe: false,
    }
}

/// How often the work slept for half a second.
pub fn waits_since(started: Instant) -> Vec<u32> {
    let waited = usize::try_from(started.elapsed().as_millis()).unwrap();
    assert_eq!(waited % 500, 0, "it slept for {waited} ms");
    vec![500; waited / 500]
}

/// The session a run is told to be, after `flag`.
pub fn session_of<'a>(arguments: &'a [String], flag: &str) -> &'a str {
    let flag = arguments.iter().position(|argument| argument == flag);
    &arguments[flag.unwrap() + 1]
}

/// What was started, with the id the recorder gives every session.
pub fn with_recorded_session(started: &Started, flag: &str) -> Vec<Value> {
    let mut runs = started.noted();
    for run in &mut runs {
        let arguments: Vec<String> = serde_json::from_value(run["args"].take()).unwrap();
        let id = session_of(&arguments, flag);
        assert_eq!(id.len(), 36);
        let recorded = "00000000-0000-4000-8000-000000000001";
        run["args"] = arguments
            .iter()
            .map(|argument| if argument == id { recorded } else { argument })
            .collect();
    }
    runs
}

/// The computer of a case whose first argument is a variable, or `null`.
pub fn machine_with(platform: Platform, name: &str, case: &Case) -> Machine {
    let computer = Computer::new(platform, FakeDisk::default());
    match case.argument::<Option<String>>(0) {
        Some(value) => computer.with_variable(name, &value).machine,
        None => computer.machine,
    }
}

/// How many entries a page has, or why there is none.
pub fn page_summary(read: TranscriptPageRead) -> Value {
    match page_json(read) {
        Value::Object(answer) if answer["status"] == "ok" => {
            json!(answer["page"]["entries"].as_array().unwrap().len())
        }
        answer => answer,
    }
}

/// Who is signed in to a home.
pub fn identity_json(identity: &AccountIdentity) -> Value {
    assert_eq!(identity.org_id, None);
    json!({
        "signedIn": identity.signed_in,
        "email": identity.email,
        "plan": identity.plan,
        "hasSubscription": identity.has_subscription,
    })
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
        for shell in [
            HookShell::ShOrPowerShell,
            HookShell::Cmd,
            HookShell::BareTokens,
        ] {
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
