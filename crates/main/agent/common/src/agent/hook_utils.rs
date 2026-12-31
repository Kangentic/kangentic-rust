//! `hook-utils.ts`: the commands an agent's CLI runs as hooks, and which hooks in a settings file are ours.
//!
//! The original writes `node "<app>/event-bridge.js" ...`. The seven bridge scripts are one program here, so
//! the command is `<app>/agent-hook event-bridge ...`: the script's old name is its first argument. That
//! keeps a hook recognizable by the same words, whichever of the two apps wrote it.

use std::sync::{LazyLock, Mutex};

use base64::Engine;
use base64::alphabet::STANDARD as STANDARD_ALPHABET;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, STANDARD};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;

use kangentic_shared_domain::activity_engine::MARK_BACKGROUND_SERVICE_TOOL;
use kangentic_shared_domain::js;
use kangentic_shared_domain::utils::{
    POWERSHELL_CURLY_DOUBLE_QUOTES, escape_percent_for_cmd, is_bare_shell_token,
};
use kangentic_shared_types::SessionEvent;

use crate::files::Files;
use crate::shared::paths::to_forward_slash;
use crate::{Platform, lock};
use kangentic_shared_types::text_enum;

/// `parseBridgeEventLine(line)`: one line of an events file as the event bridge wrote it.
///
/// The original hands on any object with a text for its `type`. An event with no `ts`, which the bridge never
/// writes, is `None` here.
#[must_use]
pub fn parse_bridge_event_line(line: &str) -> Option<SessionEvent> {
    serde_json::from_value(crate::json::parse(js::trim(line))?).ok()
}

/// The tool a browser policy points the agent at. It also marks a hook as ours.
pub const BROWSER_POLICY_REPLACEMENT_TOOL: &str = "kangentic_browser_open_pane";
/// The tool a refused edit of a Design agent names. It also marks a hook as ours.
pub const DESIGN_EDIT_SAVE_TOOL: &str = "kangentic_artifact_save";

/// The variable every session's start sets to its events file. A hook inherits it from the CLI.
pub const EVENTS_PATH_ENVIRONMENT_VARIABLE: &str = "KANGENTIC_EVENTS_PATH";
/// The events path that tells the event bridge to read that variable.
pub const EVENTS_PATH_FROM_ENVIRONMENT: &str = "env:KANGENTIC_EVENTS_PATH";

text_enum! {
    /// How a CLI hands a hook command to a shell on Windows. Each adapter names one for each command. On
    /// macOS and Linux it is always `sh -c` or `bash -c`.
    pub enum HookShell {
        /// One `-c` argument to sh, bash or Git Bash, or one `-Command` argument to PowerShell.
        ShOrPowerShell = "sh-or-powershell",
        /// `cmd /d /s /c "<command>"`, word for word.
        Cmd = "cmd",
        /// cmd with an escaped command line, which no quoted path survives. Every token has to be bare.
        BareTokens = "bare-tokens",
    }
}

text_enum! {
    /// What the hook program does. Each was a script of the original.
    pub enum HookScript {
        Event = "event-bridge",
        Status = "status-bridge",
        PlanApproval = "plan-approval-bridge",
        BackgroundShellHint = "background-shell-hint-bridge",
        BrowserPolicy = "browser-policy-bridge",
        DesignEdit = "design-edit-bridge",
        McpRelay = "mcp-relay-bridge",
    }
}

/// A path the shell of a hook cannot carry.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HookCommandError {
    #[error("Cannot quote a Windows bridge path with no drive for PowerShell: {0}")]
    NoDrive(String),
    #[error("A bare-tokens bridge command cannot carry this path: {0}")]
    NotBare(String),
}

/// The characters that go in single quotes. `$`, a backtick and `"` stay special inside double quotes in sh,
/// bash and PowerShell, `\` in sh and bash, and PowerShell reads a curly double quote as `"`. A `$` also never
/// sits beside a name, because some CLIs fill in `$NAME` themselves before any shell sees the command.
fn goes_in_single_quotes(character: char) -> bool {
    "$`\\\"".contains(character) || POWERSHELL_CURLY_DOUBLE_QUOTES.contains(&character)
}

/// Each run of the characters above in single quotes, and the runs between them in double quotes. Two of them
/// side by side share a pair, because PowerShell reads `''` inside single quotes as a quote.
fn quote_runs(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let is_single = goes_in_single_quotes(first);
        let end = rest.find(|character| goes_in_single_quotes(character) != is_single);
        let (run, after) = rest.split_at(end.unwrap_or(rest.len()));
        let quote = if is_single { '\'' } else { '"' };
        quoted.push(quote);
        quoted.push_str(run);
        quoted.push(quote);
        rest = after;
    }
    quoted
}

/// The drive, or the `//` of a share, and the rest. PowerShell ends an argument that opens with a quote at its
/// closing quote, so this part stays bare in front of the quoted runs.
fn split_drive(path: &str) -> Result<(&str, &str), HookCommandError> {
    let bytes = path.as_bytes();
    let has_drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if has_drive || path.starts_with("//") {
        Ok(path.split_at(2))
    } else {
        Err(HookCommandError::NoDrive(path.to_owned()))
    }
}

fn quote_for_sh_or_powershell(path: &str, platform: Platform) -> Result<String, HookCommandError> {
    if !path.contains(goes_in_single_quotes) {
        return Ok(format!("\"{path}\""));
    }
    if !platform.is_windows() {
        return Ok(quote_runs(path));
    }
    let (drive, rest) = split_drive(path)?;
    Ok(format!("{drive}{}", quote_runs(rest)))
}

/// A path in a command for sh. It holds for every path.
pub(crate) fn quote_for_sh(path: &str) -> String {
    if path.contains(goes_in_single_quotes) {
        quote_runs(path)
    } else {
        format!("\"{path}\"")
    }
}

/// A `$` steps outside the quotes, where cmd leaves it alone, so a CLI that fills in `$NAME` finds no name.
fn quote_for_verbatim_cmd(path: &str) -> String {
    static DOLLAR: LazyLock<Regex> = LazyLock::new(|| crate::pattern(r"(\\*)\$"));
    let escaped = escape_percent_for_cmd(path);
    format!("\"{}\"", DOLLAR.replace_all(&escaped, "${1}${1}\"$$\""))
}

/// `quoteBridgePath(filePath, windowsShell, platform)`: a path as an argument of a hook command, so the hook
/// gets it as written.
///
/// # Errors
/// When the shell cannot carry the path.
pub fn quote_bridge_path(
    path: &str,
    windows_shell: HookShell,
    platform: Platform,
) -> Result<String, HookCommandError> {
    match windows_shell {
        HookShell::Cmd if platform.is_windows() => Ok(quote_for_verbatim_cmd(path)),
        HookShell::BareTokens if platform.is_windows() => {
            if is_bare_shell_token(path) {
                Ok(path.to_owned())
            } else {
                Err(HookCommandError::NotBare(path.to_owned()))
            }
        }
        _ => quote_for_sh_or_powershell(path, platform),
    }
}

/// `encodeHookSpec(spec)`: base64 of its JSON, which is one bare token whatever it holds.
#[must_use]
pub fn encode_hook_spec(spec: &impl Serialize) -> String {
    #[expect(
        clippy::expect_used,
        reason = "a spec is a struct, a text or a JSON value, and each of them serializes"
    )]
    let spec = serde_json::to_value(spec).expect("a hook's spec serializes");
    STANDARD.encode(js::stringify(&spec))
}

/// Whether the command's last argument is a spec that names the tool. Node reads base64 that is cut off.
fn carries_kangentic_spec(command: &str, tool: &str) -> bool {
    const LENIENT: GeneralPurpose = GeneralPurpose::new(
        &STANDARD_ALPHABET,
        GeneralPurposeConfig::new()
            .with_decode_padding_mode(DecodePaddingMode::RequireNone)
            .with_decode_allow_trailing_bits(true),
    );
    let last = js::trim(command)
        .rsplit(js::is_space)
        .next()
        .unwrap_or_default();
    let encoded = last.trim_end_matches('=');
    if last.len() - encoded.len() > 2 {
        return false;
    }
    // One character left over holds no whole byte.
    let whole = encoded.len() - usize::from(encoded.len() % 4 == 1);
    let decoded = encoded
        .get(..whole)
        .and_then(|encoded| LENIENT.decode(encoded).ok());
    decoded.is_some_and(|spec| spec.windows(tool.len()).any(|part| part == tool.as_bytes()))
        && encoded
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"+/".contains(&byte))
}

/// The program that runs as an agent's hook, status line and MCP server, and the commands that call it.
#[derive(Debug, Clone)]
pub struct AgentHook {
    program: String,
    platform: Platform,
}

impl AgentHook {
    /// `program` is what [`agent_hook_program`](super::bridge_utils::agent_hook_program) answers, or a copy of
    /// that file in the agent's folder.
    #[must_use]
    pub fn new(program: &str, platform: Platform) -> Self {
        Self {
            program: to_forward_slash(program),
            platform,
        }
    }

    /// The program's path with forward slashes, for a caller that starts it without a shell.
    #[must_use]
    pub fn program(&self) -> &str {
        &self.program
    }

    /// The program at the start of a command line.
    ///
    /// Measured on Windows 11 with Git Bash, Windows PowerShell 5.1, PowerShell 7 and cmd. PowerShell takes a
    /// command that opens with a quote for a text, so the drive stays bare and the quotes come after it:
    /// `C:"/Program Files/x.exe"` starts in all three shells `ShOrPowerShell` covers. A bare whole path starts
    /// in every one of them. A relative path does not: cmd needs backslashes in it, and Git Bash cannot have
    /// them. A bare-tokens command gets them, so an adapter passes a whole path wherever that is bare.
    fn spelled(&self, windows_shell: HookShell) -> Result<String, HookCommandError> {
        if !self.platform.is_windows() {
            return Ok(quote_for_sh(&self.program));
        }
        match windows_shell {
            HookShell::ShOrPowerShell => match split_drive(&self.program) {
                Ok((drive, rest)) => Ok(format!("{drive}{}", quote_runs(rest))),
                Err(_) if is_bare_shell_token(&self.program) => Ok(self.program.clone()),
                Err(error) => Err(error),
            },
            HookShell::Cmd => Ok(quote_for_verbatim_cmd(&self.program)),
            HookShell::BareTokens => {
                let bare = quote_bridge_path(&self.program, windows_shell, self.platform)?;
                Ok(if self.platform.is_absolute(&bare) {
                    bare
                } else {
                    bare.replace('/', "\\")
                })
            }
        }
    }

    /// The one place a command that calls the hook program is written. `arguments` are bare tokens and paths
    /// that [`Self::quote_path`] quoted.
    ///
    /// # Errors
    /// When the shell cannot carry the program's path.
    pub fn command(
        &self,
        windows_shell: HookShell,
        script: HookScript,
        arguments: &[String],
    ) -> Result<String, HookCommandError> {
        let head = [self.spelled(windows_shell)?, script.as_str().to_owned()];
        Ok([&head, arguments].concat().join(" "))
    }

    /// [`quote_bridge_path`] on this computer.
    ///
    /// # Errors
    /// When the shell cannot carry the path.
    pub fn quote_path(
        &self,
        path: &str,
        windows_shell: HookShell,
    ) -> Result<String, HookCommandError> {
        quote_bridge_path(path, windows_shell, self.platform)
    }

    /// `buildBridgeCommand(windowsShell, eventBridge, eventsPath, eventType, ...directives)`
    ///
    /// # Errors
    /// When the shell cannot carry one of the two paths.
    pub fn event_command(
        &self,
        windows_shell: HookShell,
        events_path: &str,
        event_type: &str,
        directives: &[String],
    ) -> Result<String, HookCommandError> {
        let events_path = self.quote_path(events_path, windows_shell)?;
        let arguments = [&[events_path, event_type.to_owned()], directives].concat();
        self.command(windows_shell, HookScript::Event, &arguments)
    }

    /// `isKangenticHookCommand(command)`: whether 0.74.0 or this app wrote the hook.
    ///
    /// It names one of the scripts, and also something only ours has: a `.kangentic` path, our variable for
    /// the events file, a spec with our tool in it, or the path of this app's own program. A user's hook that
    /// only shares a script's name stays.
    #[must_use]
    pub fn is_kangentic_hook_command(&self, command: &str) -> bool {
        // `activity-bridge` is from before 0.74.0, and `wsl-hook.sh` is the script for a distro.
        let ours = [
            "activity-bridge",
            HookScript::Event.as_str(),
            HookScript::PlanApproval.as_str(),
            HookScript::BackgroundShellHint.as_str(),
            HookScript::BrowserPolicy.as_str(),
            HookScript::DesignEdit.as_str(),
            "wsl-hook.sh",
        ];
        if !ours.iter().any(|name| command.contains(name)) {
            return false;
        }
        let markers = [".kangentic", "/kangentic/", EVENTS_PATH_FROM_ENVIRONMENT];
        if markers.iter().any(|marker| command.contains(marker)) {
            return true;
        }
        let specs = [
            (
                HookScript::BackgroundShellHint,
                MARK_BACKGROUND_SERVICE_TOOL,
            ),
            (HookScript::BrowserPolicy, BROWSER_POLICY_REPLACEMENT_TOOL),
            (HookScript::DesignEdit, DESIGN_EDIT_SAVE_TOOL),
        ];
        let names = |script: HookScript| command.contains(script.as_str());
        specs
            .into_iter()
            .any(|(script, tool)| names(script) && carries_kangentic_spec(command, tool))
            || self.names_own_program(command)
    }

    fn names_own_program(&self, command: &str) -> bool {
        self.platform.is_absolute(&self.program)
            && HookShell::ALL.iter().any(|shell| {
                let spelled = self.spelled(*shell);
                spelled.is_ok_and(|program| command.contains(&program))
            })
    }

    /// `filterKangenticHooks(entries, getCommands)`: the user's own hooks.
    #[must_use]
    pub fn filter_kangentic_hooks<Entry>(
        &self,
        entries: Vec<Entry>,
        commands_of: impl Fn(&Entry) -> Vec<String>,
    ) -> Vec<Entry> {
        let is_ours = |entry: &Entry| {
            let commands = commands_of(entry);
            commands
                .iter()
                .any(|command| self.is_kangentic_hook_command(command))
        };
        entries
            .into_iter()
            .filter(|entry| !is_ours(entry))
            .collect()
    }
}

#[derive(Debug, thiserror::Error)]
enum SettingsError {
    #[error(transparent)]
    Disk(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

/// `safelyUpdateSettingsFile(filePath, transform, label)`: changes a JSON file, with a copy beside it until the
/// change is in. A file that is not there is left alone, and so is one for which `transform` answers `None`.
/// Nothing left in it removes the file, and its folder when that is empty. A failure is only logged.
///
/// One update runs at a time, as in the original, which never waits inside one. So `transform` starts no other.
///
/// JSON Rust cannot hold, which is half an emoji or 128 levels, fails as broken JSON does, so the user's file
/// stays as it is.
pub fn safely_update_settings_file(
    files: &dyn Files,
    platform: Platform,
    path: &str,
    transform: impl FnOnce(Value) -> Option<Value>,
    label: &str,
) {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = lock(&ONE_AT_A_TIME);
    if !files.exists(path) {
        return;
    }
    let backup = format!("{path}.kangentic-bak");
    let mut backed_up = false;
    let update = || -> Result<(), SettingsError> {
        let parsed = serde_json::from_str(&files.read_text(path)?)?;
        let Some(next) = transform(parsed).filter(|next| !next.is_null()) else {
            return Ok(());
        };
        files.copy(path, &backup)?;
        backed_up = true;
        let is_empty = match &next {
            Value::Object(members) => members.is_empty(),
            Value::Array(items) => items.is_empty(),
            _ => false,
        };
        if is_empty {
            files.remove_file(path)?;
            // Only an empty folder goes, so an error here is the usual case.
            let _ = files.remove_directory(&platform.dirname(path));
        } else {
            files.write(path, js::stringify_pretty(&next).as_bytes())?;
        }
        Ok(())
    };
    let updated = update();
    if updated.is_err() && backed_up {
        // Kept from 0.74.0: when this copy fails too, the backup below still goes.
        let _ = files.copy(&backup, path);
    }
    if backed_up {
        // A backup that stays is written over by the next one.
        let _ = files.remove_file(&backup);
    }
    if let Err(error) = updated {
        tracing::error!("[{label}] Failed to update {path}: {error}");
    }
}

#[cfg(test)]
pub(crate) mod tests;
