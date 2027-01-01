//! `command-builder.ts`: the command a Codex session starts with, and its environment.
//!
//! Everything goes in as `-c` values, for this one process, so the user's `config.toml` stays as it is. A value
//! passes through the user's shell and through Codex's TOML. It is therefore bare, or in single quotes with
//! nothing in it that a shell changes. Codex stops on a `-c` key it does not know, so try a new one on a real
//! Codex first.

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, cli_path_for_target};
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::agent::hooks::mcp_relay_env::KANGENTIC_MCP_TOKEN_ENV;
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    WslHookCopyError, copy_wsl_hook_script_into, prepare_wsl_hook_transport, wsl_reaches_loopback,
};
use kangentic_agent_common::shared::paths::{is_unix_like_shell, quote_arg, quote_multiline_arg};
use kangentic_agent_launch::git_exclude::ensure_local_git_excludes;
use kangentic_agent_launch::hooks::{
    KangenticMcpServer, McpServerInput, copy_hook_program_into, kangentic_mcp_server,
};
use kangentic_pty_output::process_tag::tag::{TASK_PROCESS_TAG_ENV, is_valid_task_tag};
use kangentic_shared_domain::js;
use kangentic_shared_types::PermissionMode;

use super::help_features::CodexHelpFeatures;
use super::hook_manager::{
    CODEX_WSL_HOOK_COPY_NAME, CodexHookRunner, CodexHookSet, build_codex_hook_overrides,
    codex_hook_copy_name, is_safe_literal, remove_legacy_hooks,
};
use super::permissions::APPROVE_FOR_ME_FLAG;
use crate::Machine;
use crate::launch::SpawnCommandOptions;
use crate::shared::filled;

/// The header the app's MCP server asks for. Codex reads its value from the environment, so the token is in no
/// command line, no scrollback and no history of a shell.
pub const KANGENTIC_MCP_TOKEN_HEADER: &str = "X-Kangentic-Token";

/// Names the user as the one who answers an approval. A Codex that has a reviewer of its own may ask that one
/// otherwise.
const USER_REVIEWER_OVERRIDE: &str = "approvals_reviewer=user";

/// Keeps out the screen that offers an update when Codex starts. An Enter meant for the agent would take it.
pub(super) const NO_STARTUP_UPDATE_PROMPT_OVERRIDE: &str = "check_for_update_on_startup=false";

/// What the app has read about this one Codex.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodexFindings {
    /// The value that marks the hooks as trusted. `None` when Codex did not confirm them, and the session then has
    /// none.
    pub hook_state_override: Option<String>,
    /// The hooks that value covers. One without its trust opens a dialog that waits for an answer.
    pub hook_set: CodexHookSet,
    /// What its help lists. `None` when nothing has read it.
    pub help_features: Option<CodexHelpFeatures>,
}

/// `{ command, hooksPassed }`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexCommand {
    pub command: String,
    /// Whether it starts the session with our hooks.
    pub hooks_passed: bool,
}

/// `mapPermissionMode(mode, features, shell)`
fn session_permission_flags(mode: PermissionMode, has_reviewer: bool) -> Vec<&'static str> {
    let (sandbox, approval) = match mode {
        PermissionMode::Plan => ("read-only", "on-request"),
        PermissionMode::DontAsk => ("read-only", "never"),
        PermissionMode::AcceptEdits => ("workspace-write", "never"),
        PermissionMode::Auto if has_reviewer => return vec![APPROVE_FOR_ME_FLAG],
        PermissionMode::Default | PermissionMode::Auto => ("workspace-write", "on-request"),
        PermissionMode::BypassPermissions => {
            return vec!["--dangerously-bypass-approvals-and-sandbox"];
        }
    };
    let mut flags = vec!["--sandbox", sandbox, "--ask-for-approval", approval];
    if has_reviewer && approval == "on-request" {
        flags.extend(["-c", USER_REVIEWER_OVERRIDE]);
    }
    flags
}

/// `mapExecPermissionMode(mode, resume, features, shell)`: for `codex exec`, which never asks. Its flags that go
/// before `resume`, and the others.
fn exec_permission_flags(
    mode: PermissionMode,
    is_resume: bool,
    has_reviewer: bool,
) -> (Option<&'static str>, Vec<String>) {
    let sandbox = match mode {
        PermissionMode::BypassPermissions => {
            return (
                None,
                vec!["--dangerously-bypass-approvals-and-sandbox".to_owned()],
            );
        }
        PermissionMode::Auto if has_reviewer => return (Some(APPROVE_FOR_ME_FLAG), Vec::new()),
        PermissionMode::Plan | PermissionMode::DontAsk => "read-only",
        PermissionMode::Default | PermissionMode::AcceptEdits | PermissionMode::Auto => {
            "workspace-write"
        }
    };
    // `codex exec resume` has no flag for the sandbox.
    let flags = if is_resume {
        vec!["-c".to_owned(), format!("sandbox_mode={sandbox}")]
    } else {
        vec!["--sandbox".to_owned(), sandbox.to_owned()]
    };
    (None, flags)
}

/// `codexEffortOverride(effort)`: Codex has no flag for the effort. A level that is not one plain word is left out.
fn effort_override(effort: Option<&str>) -> Option<String> {
    let level = js::trim(effort?);
    let is_plain = |unit: u8| unit.is_ascii_alphanumeric() || matches!(unit, b'_' | b'-');
    (!level.is_empty() && level.bytes().all(is_plain))
        .then(|| format!("model_reasoning_effort={level}"))
}

/// `codexEffortExecArgs(effort)`: the effort for a `codex exec` that no shell starts.
#[must_use]
pub fn codex_effort_exec_args(effort: Option<&str>) -> Vec<String> {
    effort_override(effort).map_or_else(Vec::new, |value| vec!["-c".to_owned(), value])
}

/// `codexMcpWiringEnabled(options)`: the address and the token of the app's MCP server, when the session gets it.
/// The arguments and the environment both ask here, because one without the other gives a server that refuses.
fn mcp_wiring(options: &SpawnCommandOptions) -> Option<(&str, &str)> {
    let url = filled(options.mcp_server_url.as_deref())?;
    let token = filled(options.mcp_server_token.as_deref())?;
    (options.mcp_server_enabled != Some(false)).then_some((url, token))
}

/// `buildCodexEnv(options)`
#[must_use]
pub fn build_codex_env(options: &SpawnCommandOptions) -> Option<IndexMap<String, String>> {
    let (_, token) = mcp_wiring(options)?;
    Some(IndexMap::from([(
        KANGENTIC_MCP_TOKEN_ENV.to_owned(),
        token.to_owned(),
    )]))
}

/// One command that is being put together.
struct Builder<'a> {
    machine: &'a Machine,
    hook: &'a AgentHook,
    options: &'a SpawnCommandOptions,
    findings: &'a CodexFindings,
}

/// `buildCodexCommandWithHooks(options)`. Reads and changes the disk: it puts what the hooks run into the folder.
#[must_use]
pub fn build_codex_command(
    machine: &Machine,
    hook: &AgentHook,
    options: &SpawnCommandOptions,
    findings: &CodexFindings,
) -> CodexCommand {
    Builder {
        machine,
        hook,
        options,
        findings,
    }
    .command()
}

impl Builder<'_> {
    fn place(&self) -> Option<&CliPlace> {
        self.options.cli_target.as_ref().map(CliTarget::place)
    }

    /// The folder of the session's own files.
    fn session_folder(&self) -> Option<String> {
        let events_path = filled(self.options.events_output_path.as_deref())?;
        Some(self.machine.platform.dirname(events_path))
    }

    /// Whether `--approve-for-me` is there to pass.
    fn has_reviewer(&self) -> bool {
        self.findings.help_features.is_some_and(|features| {
            if self.options.non_interactive {
                features.exec_approve_for_me
            } else {
                features.approve_for_me
            }
        })
    }

    fn command(&self) -> CodexCommand {
        let options = self.options;
        let platform = self.machine.platform;
        let shell = options.shell.as_deref();
        let quote = |argument: &str| quote_arg(argument, shell, platform);
        if filled(options.events_output_path.as_deref()).is_some() {
            let folder = filled(options.project_root.as_deref()).unwrap_or(&options.cwd);
            remove_legacy_hooks(self.machine, self.hook, folder);
        }

        let target = options.cli_target.as_ref();
        let program = target.map_or(options.agent_path.as_str(), CliTarget::linux_cli_path);
        let resumed = filled(options.session_id.as_deref()).filter(|_| options.resume);
        let is_exec = options.non_interactive;

        // Each part is quoted by itself. One that is a plain word stays as it is.
        let mut parts = vec![program.to_owned()];
        let (before_resume, permission_flags) = if is_exec {
            exec_permission_flags(
                options.permission_mode,
                resumed.is_some(),
                self.has_reviewer(),
            )
        } else {
            let flags = session_permission_flags(options.permission_mode, self.has_reviewer());
            (None, flags.into_iter().map(str::to_owned).collect())
        };
        if is_exec {
            parts.push("exec".to_owned());
            parts.extend(before_resume.map(str::to_owned));
        }
        if let Some(session_id) = resumed {
            parts.extend(["resume".to_owned(), session_id.to_owned()]);
        }
        // `codex exec resume` has no flag for the folder.
        if !(is_exec && resumed.is_some()) {
            let folder = cli_path_for_target(&options.cwd, self.place(), platform);
            parts.extend(["-C".to_owned(), folder]);
        }
        parts.extend(permission_flags);
        let launch_options = options.launch_options.as_ref();
        if launch_options.is_some_and(|chosen| chosen.get("disableApps") == Some(&true)) {
            // The connector of ChatGPT's apps can hold up the start.
            parts.extend(["--disable", "apps"].map(str::to_owned));
        }
        if let Some(model) = filled(options.model.as_deref().map(js::trim)) {
            parts.extend(["--model".to_owned(), model.to_owned()]);
        }
        let mcp = self.mcp_overrides();
        let hooks = self.hook_overrides();
        let hooks_passed = !hooks.is_empty();
        let values = effort_override(options.effort.as_deref())
            .into_iter()
            .chain(mcp)
            .chain(self.task_tag_override())
            .chain([NO_STARTUP_UPDATE_PROMPT_OVERRIDE.to_owned()])
            .chain(hooks);
        parts.extend(values.flat_map(|value| ["-c".to_owned(), value]));

        let mut parts: Vec<String> = parts.iter().map(|part| quote(part)).collect();
        if let Some(prompt) = filled(options.prompt.as_deref()) {
            let is_unix_like = filled(shell).map_or(!platform.is_windows(), is_unix_like_shell);
            parts.push(if is_unix_like {
                quote_multiline_arg(prompt, shell, platform)
            } else {
                quote_multiline_arg(&prompt.replace('"', "'"), shell, platform)
            });
        }
        CodexCommand {
            command: parts.join(" "),
            hooks_passed,
        }
    }

    /// `buildMcpConfigArgs(options)`
    fn mcp_overrides(&self) -> Vec<String> {
        let Some((url, token)) = mcp_wiring(self.options) else {
            return Vec::new();
        };
        if let Some(place) = self.place().filter(|place| !wsl_reaches_loopback(place)) {
            return self.mcp_bridge_overrides(url, token, place);
        }
        vec![
            format!("mcp_servers.kangentic.url={url}"),
            format!(
                "mcp_servers.kangentic.env_http_headers.{KANGENTIC_MCP_TOKEN_HEADER}={KANGENTIC_MCP_TOKEN_ENV}"
            ),
        ]
    }

    /// `buildWslMcpBridgeArgs(options, place)`: for a Codex that does not reach this computer's own address. The
    /// token goes to the bridge by the name of its variable.
    fn mcp_bridge_overrides(&self, url: &str, token: &str, place: &CliPlace) -> Vec<String> {
        let Some(directory) = self.session_folder() else {
            return Vec::new();
        };
        let input = McpServerInput {
            url,
            token,
            place: Some(place),
            directory: &directory,
        };
        let server = kangentic_mcp_server(&*self.machine.disk, self.machine.platform, input);
        let (launch, token_env) = match server {
            Ok(KangenticMcpServer::Stdio {
                launch, token_env, ..
            }) => (launch, token_env),
            Ok(KangenticMcpServer::Http { .. }) => return Vec::new(),
            Err(error) => {
                tracing::warn!(
                    "[codex] Could not prepare the WSL MCP bridge; the session runs without Kangentic tools: {error}"
                );
                return Vec::new();
            }
        };
        if !is_safe_literal(&launch.command)
            || !launch.args.iter().all(|value| is_safe_literal(value))
        {
            tracing::warn!(
                "[codex] The WSL MCP bridge path holds a character Codex cannot be passed safely; the session runs without Kangentic tools"
            );
            return Vec::new();
        }
        let args: Vec<String> = launch
            .args
            .iter()
            .map(|value| format!("'{value}'"))
            .collect();
        vec![
            format!("mcp_servers.kangentic.command='{}'", launch.command),
            format!("mcp_servers.kangentic.args=[{}]", args.join(",")),
            format!("mcp_servers.kangentic.env_vars=['{token_env}']"),
        ]
    }

    /// `buildTaskProcessTagArgs(options)`: the task's tag, for the shells Codex starts. A user can have Codex hand
    /// down only a part of its environment, and what the task left running could then not be found.
    fn task_tag_override(&self) -> Option<String> {
        let tag = self.options.task_process_tag.as_deref()?;
        is_valid_task_tag(tag)
            .then(|| format!("shell_environment_policy.set.{TASK_PROCESS_TAG_ENV}={tag}"))
    }

    /// `buildHookArgs(options)`: the hooks and Codex's trust in them, or nothing when one of the two is missing.
    fn hook_overrides(&self) -> Vec<String> {
        let (Some(session_folder), Some(state)) = (
            self.session_folder(),
            filled(self.findings.hook_state_override.as_deref()),
        ) else {
            return Vec::new();
        };
        let is_elsewhere = self.place().is_some();
        if let Err(error) = self.place_hook(&session_folder, is_elsewhere) {
            if is_elsewhere {
                tracing::warn!(
                    "[codex] Could not prepare the WSL hook script; the session runs without hooks: {error}"
                );
            } else {
                tracing::warn!(
                    "[codex] Could not copy the event bridge into the workspace; the session runs without hooks: {error}"
                );
            }
            return Vec::new();
        }
        let runner = if is_elsewhere {
            CodexHookRunner::Wsl
        } else {
            CodexHookRunner::Program
        };
        // Nobody waits for the user when Codex's own reviewer answers.
        let user_answers =
            !(self.options.permission_mode == PermissionMode::Auto && self.has_reviewer());
        let mut values = build_codex_hook_overrides(
            self.machine.platform,
            runner,
            self.findings.hook_set,
            user_answers,
        );
        values.push(state.to_owned());
        values
    }

    /// Puts what the hooks run into the session's folder, out of git's sight.
    fn place_hook(&self, session_folder: &str, is_elsewhere: bool) -> Result<(), WslHookCopyError> {
        let Machine { disk, platform, .. } = self.machine;
        let (files, platform, folder) = (&**disk, *platform, self.options.cwd.as_str());
        ensure_local_git_excludes(files, platform, folder, &[".kangentic/"]);
        if is_elsewhere {
            prepare_wsl_hook_transport(files, session_folder, platform)?;
            copy_wsl_hook_script_into(files, folder, CODEX_WSL_HOOK_COPY_NAME, platform)?;
        } else {
            let name = codex_hook_copy_name(platform);
            copy_hook_program_into(files, platform, self.hook.program(), folder, name)?;
        }
        Ok(())
    }
}
