//! `pty-spawn.ts`: the arguments, the environment and the folder a terminal's shell starts with.

use indexmap::IndexMap;
use kangentic_agent_common::agent::hooks::mcp_relay_env::{
    KANGENTIC_MCP_TOKEN_ENV, KANGENTIC_MCP_URL_ENV,
};
use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::child_env::{Environment, child_process_env_over};
use kangentic_agent_common::shared::paths::is_unc_path;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_pty_output::process_tag::tag::parse_wsl_shell_spec;
use kangentic_shared_domain::js;
use kangentic_shared_domain::utils::{
    escape_for_powershell_single_quoted, escape_percent_for_cmd, is_cmd_shell, is_fish_shell,
    is_nushell_shell, is_powershell_shell,
};
use serde::Serialize;

pub mod failure;

use super::FISH_START_ARGS;
use crate::Platform;

/// A shell with the arguments it starts with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShellInvocation {
    pub exe: String,
    pub args: Vec<String>,
}

/// `resolveShellArgs(shell)`
#[must_use]
pub fn resolve_shell_args(shell: &str) -> ShellInvocation {
    let shell_name = shell.to_lowercase();
    if parse_wsl_shell_spec(shell).is_some() {
        let mut parts = js::trim(shell)
            .split(js::is_space)
            .filter(|part| !part.is_empty());
        let program = parts.next().unwrap_or_default();
        let has_extension = program.to_lowercase().ends_with(".exe");
        return ShellInvocation {
            exe: format!("{program}{}", if has_extension { "" } else { ".exe" }),
            args: parts.map(str::to_owned).collect(),
        };
    }
    let args: &[&str] = if is_fish_shell(&shell_name) {
        &FISH_START_ARGS
    } else if is_nushell_shell(&shell_name) || shell_name.contains("cmd") {
        // A path that only holds `cmd` counts here too, as in the original.
        &[]
    } else if is_powershell_shell(&shell_name) {
        &["-NoLogo"]
    } else {
        &["--login"]
    };
    ShellInvocation {
        exe: shell.to_owned(),
        args: args.iter().map(|&argument| argument.to_owned()).collect(),
    }
}

/// Better than the original, where PowerShell writes the line that starts an agent into its history for good. Windows
/// PowerShell reads all of that file before it takes a line, and it needs seconds once thousands of agents have started.
///
/// This runs after the user's profile. The line stays for the arrow keys of its own terminal and is not written to the file.
/// Every other line goes where the user's own settings, or PowerShell's, send it. It says nothing when something fails.
pub const KEEP_AGENT_LINES_OUT_OF_HISTORY: [&str; 3] = [
    "-NoExit",
    "-Command",
    "& { try { if (Get-Module PSReadLine) { \
     $own = (Get-PSReadLineOption).AddToHistoryHandler; \
     $kept = 'Microsoft.PowerShell.AddToHistoryOption' -as [type]; \
     $not = if ($kept) { $kept::MemoryOnly } else { $false }; \
     Set-PSReadLineOption -AddToHistoryHandler { param($line) \
     if ($line -clike 'Clear-Host; & *' -or $line -clike 'Clear-Host; . *launch.ps1*') { $not } elseif ($own) { $own.Invoke($line) } else { $true } \
     }.GetNewClosure() } } catch { } }",
];

/// [`resolve_shell_args`] for a shell in which the app types the line of an agent.
#[must_use]
pub fn resolve_agent_shell_args(shell: &str) -> ShellInvocation {
    let mut invocation = resolve_shell_args(shell);
    if is_powershell_shell(shell) {
        let quiet = KEEP_AGENT_LINES_OUT_OF_HISTORY;
        invocation.args.extend(quiet.map(str::to_owned));
    }
    invocation
}

/// `FULL_REPAINT_ENV_KEY`
pub const FULL_REPAINT_ENV_KEY: &str = "CLAUDE_CODE_ALT_SCREEN_FULL_REPAINT";
/// `SCROLL_SPEED_ENV_KEY`
pub const SCROLL_SPEED_ENV_KEY: &str = "CLAUDE_CODE_SCROLL_SPEED";

/// What the user may have set for every session, so it is passed on.
const KEPT_KEYS: [&str; 2] = [FULL_REPAINT_ENV_KEY, SCROLL_SPEED_ENV_KEY];

/// `SPAWN_SETTABLE_CLAUDE_CODE_KEYS`: what an adapter may set for one start. Inherited, they are dropped.
pub const SPAWN_SETTABLE_KEYS: [&str; 3] = [
    "CLAUDE_CODE_NO_FLICKER",
    "CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN",
    "CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG",
];

/// `buildSpawnEnv(inputEnv, shimSetKeys)`: a terminal's environment.
///
/// `inherited` is the app's own ([`process_environment`]). An app started from an agent's terminal holds that
/// agent's session in it, and a new agent must not take itself for its child. `shim_set_keys` are the
/// variables the agent's `.cmd` would have set.
///
/// [`process_environment`]: kangentic_agent_common::shared::child_env::process_environment
#[must_use]
pub fn build_spawn_env(
    inherited: &Environment,
    own: Option<&Environment>,
    shim_set_keys: &[String],
) -> Environment {
    let sets = |key: &str| own.is_some_and(|own| own.contains_key(key));
    let set_by_shim = |key: &str| shim_set_keys.iter().any(|set| set == key);
    let overrides = own.into_iter().flatten();
    let mut environment = child_process_env_over(
        inherited,
        overrides.map(|(key, value)| (key.as_str(), Some(value.as_str()))),
    );
    let drops_no_color =
        environment.contains_key("CLAUDECODE") && !sets("NO_COLOR") && !set_by_shim("NO_COLOR");
    environment.retain(|key, _| {
        let key = key.as_str();
        match key {
            "CLAUDECODE" => false,
            "NO_COLOR" => !drops_no_color,
            KANGENTIC_MCP_URL_ENV | KANGENTIC_MCP_TOKEN_ENV => sets(key),
            _ if !key.starts_with("CLAUDE_CODE_") => true,
            _ => {
                let set_for_this_start = SPAWN_SETTABLE_KEYS.contains(&key) && sets(key);
                KEPT_KEYS.contains(&key) || set_for_this_start || set_by_shim(key)
            }
        }
    });
    if environment.get("TERM").is_none_or(String::is_empty) {
        environment.insert("TERM".to_owned(), "xterm-256color".to_owned());
    }
    environment
}

/// Where a shell starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnCwdResolution {
    pub effective_cwd: String,
    /// What is typed first, to reach a folder the shell cannot be started in.
    pub cwd_fixup_command: Option<String>,
}

/// `resolveSpawnCwd(input)`: the folder a shell starts in. A folder that is gone becomes `home`.
#[must_use]
pub fn resolve_spawn_cwd(
    requested_cwd: &str,
    shell_name: &str,
    platform: Platform,
    home: &str,
    files: &dyn Files,
    usage: &dyn UsageEvents,
) -> SpawnCwdResolution {
    let mut effective_cwd = requested_cwd;
    if !files.exists(requested_cwd) {
        effective_cwd = home;
        let props = [
            ("source", "pty_spawn_cwd_missing"),
            (
                "message",
                "CWD does not exist, falling back to home directory",
            ),
            ("platform", platform.as_str()),
        ];
        let props = props.map(|(name, value)| (name.to_owned(), value.into()));
        usage.track_event("app_error", Some(IndexMap::from(props)));
    }
    let mut cwd_fixup_command = None;
    if platform.is_windows() {
        if is_unc_path(effective_cwd) && is_cmd_shell(shell_name) {
            cwd_fixup_command = Some(format!(
                "pushd \"{}\"",
                escape_percent_for_cmd(effective_cwd)
            ));
            effective_cwd = home;
        } else if is_powershell_shell(shell_name) && effective_cwd.contains(['[', ']']) {
            let escaped = escape_for_powershell_single_quoted(effective_cwd);
            cwd_fixup_command = Some(format!("Set-Location -LiteralPath '{escaped}'"));
        }
    }
    SpawnCwdResolution {
        effective_cwd: effective_cwd.to_owned(),
        cwd_fixup_command,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use crate::testing::disk::MemoryDisk;
    use kangentic_analytics::analytics::umami::UmamiProps;
    use kangentic_port_fixtures::load;
    use serde_json::json;

    use super::*;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[derive(Default)]
    struct Events(Mutex<Vec<(String, Option<UmamiProps>)>>);

    impl UsageEvents for Events {
        fn track_event(&self, name: &str, props: Option<UmamiProps>) {
            self.0.lock().unwrap().push((name.to_owned(), props));
        }

        fn client_id(&self) -> Option<String> {
            None
        }
    }

    #[test]
    fn starts_a_shell_as_the_original() {
        for case in load(CRATE, "shell-args") {
            case.assert_returns(&resolve_shell_args(&case.argument::<String>(0)));
        }
    }

    #[test]
    fn builds_the_environment_of_the_original() {
        for case in load(CRATE, "spawn-env") {
            let own: Option<Environment> = case.argument(1);
            let keys: Vec<String> = case.argument(2);
            let environment = build_spawn_env(&case.argument(0), own.as_ref(), &keys);
            case.assert_returns(&Vec::from_iter(environment));
        }
    }

    #[test]
    fn starts_in_the_folder_the_original_starts_in() {
        for case in load(CRATE, "spawn-cwd") {
            let (cwd, shell): (String, String) = (case.argument(0), case.argument(2));
            let (there, platform): (bool, Platform) = (case.argument(1), case.argument(3));
            let events = Events::default();
            let files = MemoryDisk::new(case.files());
            let resolved = resolve_spawn_cwd(&cwd, &shell, platform, "~home~", &files, &events);
            case.assert_returns(&json!({
                "atHome": resolved.effective_cwd == "~home~",
                "cwdFixupCommand": resolved.cwd_fixup_command,
            }));
            if resolved.effective_cwd != "~home~" {
                assert_eq!(resolved.effective_cwd, cwd);
            }
            assert_eq!(events.0.lock().unwrap().len(), usize::from(!there), "{cwd}");
        }
    }
}
