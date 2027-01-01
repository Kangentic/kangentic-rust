//! What the tests of both agents share.

use std::collections::BTreeMap;

use kangentic_agent_adapters_shared::antigravity_qwen::handoff::HandoffText;
use kangentic_agent_adapters_shared::antigravity_qwen::spawn::SpawnOptions;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, SshCliPlace, SshRoot, WslCliPlace,
};
use kangentic_agent_common::agent::wsl_distro::{NetworkingMode, WslDistroFacts};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::conversation::TranscriptPageReadRequest;
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{OrUnknown, PermissionMode, TranscriptPageDirection};
use serde::Deserialize;

/// The part of the shared cleanup these inputs reach.
pub struct Cleanup;

impl HandoffText for Cleanup {
    fn filter_noise_lines<'text>(
        &self,
        lines: Vec<&'text str>,
        agent_patterns: &[JsRegex],
    ) -> Vec<&'text str> {
        let shared = [
            r"^[─━═╌╍┄┅┈┉-]{10,}",
            r"^PS\s+[A-Z]:\\",
            r"Press Ctrl.?C again to exit",
            r"^[❯›>]\s*$",
            r"^[\s─━═╌╍┄┅┈┉\-|│┃╎╏┆┇┊┋╭╮╰╯┌┐└┘├┤┬┴┼]+$",
        ]
        .map(|pattern| JsRegex::new(pattern, ""));
        let is_noise = |line: &str| {
            let mut patterns = shared.iter().chain(agent_patterns);
            patterns.any(|pattern| pattern.is_match(line))
        };
        lines.into_iter().filter(|line| !is_noise(line)).collect()
    }

    fn finalize_transcript(&self, text: &str) -> Option<String> {
        let text = JsRegex::new(r"\n{3,}", "g").replace_all_with(text, |_| "\n\n".to_owned());
        Some(text.trim().to_owned()).filter(|text| !text.is_empty())
    }
}

/// The options of a recorded launch.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Launch {
    pub agent_path: String,
    cwd: String,
    project_root: Option<String>,
    permission_mode: Option<OrUnknown<PermissionMode>>,
    prompt: Option<String>,
    session_id: Option<String>,
    #[serde(default)]
    resume: bool,
    #[serde(default)]
    non_interactive: bool,
    shell: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    status_output_path: Option<String>,
    events_output_path: Option<String>,
    mcp_server_enabled: Option<bool>,
    mcp_server_url: Option<String>,
    mcp_server_token: Option<String>,
    #[serde(default)]
    capture_prompt_text: bool,
}

impl Launch {
    pub fn options<'a>(&'a self, cli_target: Option<&'a CliTarget>) -> SpawnOptions<'a> {
        let mut options = SpawnOptions::new(&self.agent_path, &self.cwd);
        if let Some(mode) = &self.permission_mode {
            options.permission_mode = mode.clone();
        }
        SpawnOptions {
            project_root: self.project_root.as_deref(),
            prompt: self.prompt.as_deref(),
            session_id: self.session_id.as_deref(),
            resume: self.resume,
            non_interactive: self.non_interactive,
            shell: self.shell.as_deref(),
            model: self.model.as_deref(),
            effort: self.effort.as_deref(),
            status_output_path: self.status_output_path.as_deref(),
            events_output_path: self.events_output_path.as_deref(),
            cli_target,
            mcp_server_enabled: self.mcp_server_enabled,
            mcp_server_url: self.mcp_server_url.as_deref(),
            mcp_server_token: self.mcp_server_token.as_deref(),
            capture_prompt_text: self.capture_prompt_text,
            ..options
        }
    }
}

/// `TranscriptPageReadRequest` of a recording.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageRequest {
    direction: TranscriptPageDirection,
    cursor: Option<String>,
    position: Option<u64>,
    max_bytes: u64,
}

impl From<PageRequest> for TranscriptPageReadRequest {
    fn from(asked: PageRequest) -> Self {
        Self {
            direction: asked.direction,
            cursor: asked.cursor,
            position: asked.position,
            until_position: None,
            max_bytes: asked.max_bytes,
            source_token: None,
            probe: false,
        }
    }
}

/// Asks for the start of a conversation.
pub fn first_page() -> TranscriptPageReadRequest {
    TranscriptPageReadRequest {
        direction: TranscriptPageDirection::After,
        cursor: Some("j:0:0".to_owned()),
        position: None,
        until_position: None,
        max_bytes: 65_536,
        source_token: None,
        probe: false,
    }
}

/// `placeOf` of the recordings.
pub fn place_of(name: &str) -> Option<CliPlace> {
    match name {
        "here" => None,
        "distro" => Some(CliPlace::Wsl(WslCliPlace {
            distro: "Ubuntu".to_owned(),
            facts: WslDistroFacts {
                distro: "Ubuntu".to_owned(),
                home_linux: "/home/dev".to_owned(),
                home_unc: r"\\wsl.localhost\Ubuntu\home\dev".to_owned(),
                unc_root: r"\\wsl.localhost\Ubuntu".to_owned(),
                interactive_path: "/usr/bin".to_owned(),
                env: indexmap::IndexMap::new(),
                networking_mode: NetworkingMode::Nat,
            },
            linux_cli_path: None,
        })),
        "host" => Some(CliPlace::Ssh(SshCliPlace {
            host_id: "host-a".to_owned(),
            home: "/home/dev".to_owned(),
            shell_name: "bash".to_owned(),
            local_home: r"C:\mirror".to_owned(),
            roots: vec![SshRoot {
                local: r"C:\shop".to_owned(),
                host: "/home/dev/shop".to_owned(),
            }],
            files: None,
            linux_cli_path: None,
        })),
        name => unreachable!("no place {name}"),
    }
}

pub fn target_of(name: &str, linux_cli_path: &str) -> Option<CliTarget> {
    place_of(name).map(|place| CliTarget::new(place, linux_cli_path))
}

/// The files the port left, as the original leaves them: `words` turns this app's program into the original's
/// scripts, which stay where they are.
pub fn as_the_original(
    case: &Case,
    platform: Platform,
    files: BTreeMap<String, String>,
    words: impl Fn(&str) -> String,
) -> BTreeMap<String, String> {
    let (hook, scripts) = if platform.is_windows() {
        ("C:/app/kangentic-hook.exe", "C:/app/src/")
    } else {
        ("/app/kangentic-hook", "/app/src/")
    };
    let theirs = case
        .files()
        .iter()
        .filter(|(path, _)| path.starts_with(scripts));
    let theirs = theirs.map(|(path, text)| (path.clone(), text.clone()));
    let ours = files.into_iter().filter(|(path, _)| path != hook);
    ours.map(|(path, text)| (words(&path), words(&text)))
        .chain(theirs)
        .collect()
}
