//! `command-builder.ts`: the command and the environment that start Kilo.

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::paths::quote_arg;
use kangentic_agent_launch::disk::Disk;
use kangentic_agent_launch::hooks::KangenticMcpServer;
use kangentic_agents_opencode_goose::opencode::{
    activity_plugin_url, open_code_kangentic_mcp_entry, packaged_plugin_script,
};
use kangentic_agents_opencode_goose::spawn::{PluginFolders, quote_prompt};
use kangentic_shared_domain::js;
use kangentic_shared_types::{AgentExecutionServerAuth, OrUnknown, PermissionMode, ResolvedExecutionTarget};
use serde_json::{Map, Value, json};

use super::version::kilo_supports_auto_approve;
use crate::adapter::{SpawnCommandOptions, filled};

pub const KILO_DEFAULT_SERVER_USERNAME: &str = "kilo";
pub const KILO_REMOTE_SESSION_NOT_CREATED: &str =
    "The Kilo CLI server made no session for this task. Check its URL and password with Test connection.";

/// Why a session on a server cannot be started, in words for the user, who can put it right.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct KiloCommandError(pub String);

/// `kiloServerUsername(auth)`
#[must_use]
pub fn kilo_server_username(username: &str) -> &str {
    filled(Some(js::trim(username))).unwrap_or(KILO_DEFAULT_SERVER_USERNAME)
}

/// The agent that changes nothing.
const READ_ONLY_AGENT: &str = "ask";

/// `KILO_KANGENTIC_TOOL_ALLOW`: the agents that ask before each tool may call the app's own.
pub(super) fn kangentic_tool_allow() -> Map<String, Value> {
    let allow = json!({ "permission": { "kangentic_*": "allow" } });
    ["plan", READ_ONLY_AGENT]
        .into_iter()
        .map(|agent| (agent.to_owned(), allow.clone()))
        .collect()
}

/// `KILO_READ_ONLY_ASK_PERMISSION`. Kilo takes the last rule that matches, so the order counts.
fn read_only_ask_permission() -> Value {
    json!({
        "*": "deny",
        "bash": "deny",
        "edit": "deny",
        "write": "deny",
        "task": "deny",
        "notebook_edit": "deny",
        "notebook_execute": "deny",
        "agent_manager": "deny",
        "repo_clone": "deny",
        "read": "allow",
        "grep": "allow",
        "glob": "allow",
        "list": "allow",
        "question": "allow",
        "webfetch": "allow",
        "websearch": "allow",
        "kangentic_*": "allow",
    })
}

/// `kiloAgentFor(mode)`. `None` leaves the agent to Kilo.
#[must_use]
pub fn kilo_agent_for(mode: &OrUnknown<PermissionMode>) -> Option<&'static str> {
    match mode.known() {
        Some(PermissionMode::Plan) => Some("plan"),
        Some(PermissionMode::Default) => None,
        _ => Some("code"),
    }
}

/// `buildKiloCommand(options, cliVersion, remoteFailure)`
///
/// # Errors
/// When the session is on a server that made none for it: `remote_failure`, when that says why.
pub fn build_kilo_command(
    options: &SpawnCommandOptions,
    cli_version: Option<&str>,
    remote_failure: Option<&str>,
    platform: Platform,
) -> Result<String, KiloCommandError> {
    let shell = options.shell.as_deref();
    let quote = |argument: &str| quote_arg(argument, shell, platform);
    let session_id = filled(options.session_id.as_deref());
    let mut parts = vec![quote(&options.agent_path)];
    let mut push = |flag: &str, value: String| parts.extend([flag.to_owned(), value]);

    if let Some(target) = &options.execution_target {
        let Some(session_id) = session_id else {
            let failure = remote_failure.unwrap_or(KILO_REMOTE_SESSION_NOT_CREATED);
            return Err(KiloCommandError(failure.to_owned()));
        };
        attach(target, quote, &mut push);
        push("--session", quote(session_id));
        return Ok(parts.join(" "));
    }

    let resumed = session_id.filter(|_| options.resume);
    let is_bypass = options.permission_mode == PermissionMode::BypassPermissions;
    let auto_approves = !options.read_only && is_bypass && kilo_supports_auto_approve(cli_version);
    if let Some(session_id) = resumed {
        push("--session", quote(session_id));
    }
    let agent = if options.read_only {
        Some(READ_ONLY_AGENT)
    } else if resumed.is_some() && options.keep_session_permission_mode {
        None
    } else {
        kilo_agent_for(&options.permission_mode)
    };
    if let Some(agent) = agent {
        push("--agent", quote(agent));
    }
    if let Some(model) = filled(options.model.as_deref().map(js::trim)) {
        push("--model", quote(model));
    }
    if let Some(prompt) = filled(options.prompt.as_deref()).filter(|_| resumed.is_none()) {
        push("--prompt", quote_prompt(prompt, shell, platform));
    }
    if auto_approves {
        parts.insert(1, "--auto".to_owned());
    }
    Ok(parts.join(" "))
}

/// The first part of `buildKiloAttachCommand`. The password is only in the environment.
fn attach(
    target: &ResolvedExecutionTarget,
    quote: impl Fn(&str) -> String,
    push: &mut impl FnMut(&str, String),
) {
    push("attach", quote(&target.url));
    if let Some(folder) = filled(target.working_directory.as_deref()) {
        push("--dir", quote(folder));
    }
    if let AgentExecutionServerAuth::Basic { username, .. } = &target.auth {
        let username = kilo_server_username(username);
        if username != KILO_DEFAULT_SERVER_USERNAME {
            push("-u", quote(username));
        }
    }
}

/// Where the activity plugin that ships with the app is found.
#[derive(Clone, Copy)]
pub struct KiloEnvironment<'a> {
    pub disk: &'a dyn Disk,
    pub platform: Platform,
    pub plugins: &'a PluginFolders,
}

/// `buildKiloEnv(options)`. `None` when there is nothing to tell Kilo.
#[must_use]
pub fn build_kilo_env(
    options: &SpawnCommandOptions,
    place: KiloEnvironment<'_>,
) -> Option<IndexMap<String, String>> {
    if let Some(target) = &options.execution_target {
        let AgentExecutionServerAuth::Basic { password, .. } = &target.auth else {
            return None;
        };
        let password = filled(Some(&password.0))?;
        let variable = ("KILO_SERVER_PASSWORD".to_owned(), password.to_owned());
        return Some(IndexMap::from([variable]));
    }
    let KiloEnvironment {
        disk,
        platform,
        plugins,
    } = place;
    let mut config = Map::new();
    if filled(options.events_output_path.as_deref()).is_some() {
        let script = packaged_plugin_script(disk, platform, plugins, false);
        if let Some(url) = script.and_then(|script| activity_plugin_url(&script, None, platform)) {
            config.insert("plugin".to_owned(), json!([url]));
        }
    }
    let mut agents = None;
    if let Some((url, token)) = options.mcp_server() {
        let server = KangenticMcpServer::Http {
            url: url.to_owned(),
            token: token.to_owned(),
        };
        let entry = open_code_kangentic_mcp_entry(&server);
        config.insert("mcp".to_owned(), json!({ "kangentic": entry }));
        agents = Some(kangentic_tool_allow());
    }
    if options.read_only {
        let ask = json!({ "permission": read_only_ask_permission() });
        agents
            .get_or_insert_with(kangentic_tool_allow)
            .insert(READ_ONLY_AGENT.to_owned(), ask);
    }
    if let Some(agents) = agents {
        config.insert("agent".to_owned(), agents.into());
    }
    Some(kilo_environment(config))
}

/// The variables of a Kilo on this computer, which leaves a daemon that runs already alone.
pub(super) fn kilo_environment(config: Map<String, Value>) -> IndexMap<String, String> {
    let mut environment = IndexMap::from([("KILO_NO_DAEMON".to_owned(), "1".to_owned())]);
    if !config.is_empty() {
        let config = js::stringify(&Value::Object(config));
        environment.insert("KILO_CONFIG_CONTENT".to_owned(), config);
    }
    environment
}
