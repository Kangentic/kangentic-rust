//! `typed-launch.ts`: the line typed into a shell to start an agent, and the file it goes through when a
//! terminal or cmd could not take the line whole.
//!
//! - A POSIX terminal keeps about 1000 bytes of a line typed while the shell still starts, so a longer
//!   command goes into a file the shell reads.
//! - cmd refuses a line past 8190 characters, so it gets a batch file.
//! - A program behind a `.cmd` gets its arguments through cmd, whatever the shell. Past cmd's limit, or with
//!   a character cmd acts on, the program behind it is started directly.

use kangentic_agent_common::agent::cli::npm_shim_target::{
    BatchShimGiveUp, BatchShimGiveUpDetail, BatchShimLaunch, is_windows_batch_shim,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::shared::paths::{
    adapt_command_for_shell, build_spawn_clear_prelude, is_unc_path, parse_wsl_unc_path, quote_arg,
    quote_multiline_arg, to_wsl_path,
};
use kangentic_pty_output::process_tag::tag::{WslShellSpec, parse_wsl_shell_spec};
use kangentic_shared_domain::js;
use kangentic_shared_domain::utils::{
    is_cmd_shell, is_fish_shell, is_nushell_shell, is_powershell_shell, quote_cmd_executable,
    shell_program_name,
};
use serde::Serialize;

use super::agent_start_refused::{AgentStartRefusedError, BatchShimRefusedFor, StartRefusal};
use crate::Platform;

/// `WINDOWS_COMMAND_LINE_LIMIT`: characters `CreateProcess` takes, without the NUL at the end.
pub const WINDOWS_COMMAND_LINE_LIMIT: usize = 32_766;
/// `CMD_COMMAND_LINE_LIMIT`
pub const CMD_COMMAND_LINE_LIMIT: usize = 8_191;
/// `LINUX_ARGUMENT_BYTE_LIMIT`: bytes Linux takes in one argument.
pub const LINUX_ARGUMENT_BYTE_LIMIT: usize = 131_072;
/// `TYPED_LINE_BYTE_BUDGET`: bytes typed into a POSIX terminal, Enter included.
pub const TYPED_LINE_BYTE_BUDGET: usize = 900;
/// `CMD_TYPED_LINE_BYTE_BUDGET`: the same for cmd.
pub const CMD_TYPED_LINE_BYTE_BUDGET: usize = 7000;

/// `launchRunsOnLinux(input)`
#[must_use]
pub fn launch_runs_on_linux(shell: &str, platform: Platform) -> bool {
    platform == Platform::Linux || (platform.is_windows() && parse_wsl_shell_spec(shell).is_some())
}

/// `commandLineLimit(input)`: characters the program's command line may have, or `None` for no such limit.
#[must_use]
pub fn command_line_limit(program: &str, shell: &str, platform: Platform) -> Option<usize> {
    if !platform.is_windows() || parse_wsl_shell_spec(shell).is_some() {
        return None;
    }
    let through_cmd = is_cmd_shell(&shell.to_lowercase()) || is_windows_batch_shim(program);
    Some(if through_cmd {
        CMD_COMMAND_LINE_LIMIT
    } else {
        WINDOWS_COMMAND_LINE_LIMIT
    })
}

/// The program a command starts with, without its quotes.
fn command_head(command: &str) -> String {
    let trimmed = js::trim_start(command);
    if let Some(quoted) = trimmed.strip_prefix('\'') {
        return posix_quoted_head(quoted).unwrap_or_else(|| quoted.to_owned());
    }
    if let Some(quoted) = trimmed.strip_prefix('"') {
        return quoted.split('"').next().unwrap_or_default().to_owned();
    }
    trimmed
        .split(js::is_space)
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// A text in single quotes up to its last quote, where `'\''` stands for one. `None` with no closing quote.
fn posix_quoted_head(mut rest: &str) -> Option<String> {
    let mut head = String::new();
    loop {
        let closing = rest.find('\'')?;
        head.push_str(&rest[..closing]);
        let after = &rest[closing..];
        match after.strip_prefix(r"'\''") {
            // With no quote after it, the escape is a closing quote and the text ends there.
            Some(more) if more.contains('\'') => {
                head.push('\'');
                rest = more;
            }
            _ => return Some(head),
        }
    }
}

/// The characters the program's command line has once the shell has read its own escapes.
fn process_command_line_length(command: &str, shell_name: &str) -> usize {
    let length = js::length(command);
    if is_powershell_shell(shell_name) {
        let mut escapes = 0;
        let mut characters = command.chars();
        while let Some(character) = characters.next() {
            if character == '`' && characters.next().is_some() {
                escapes += 1;
            }
        }
        return length - escapes;
    }
    if is_cmd_shell(shell_name) {
        return length;
    }
    length + command.matches('"').count()
}

/// `commandFitsShell(input)`
#[must_use]
pub fn command_fits_shell(command: &str, shell: &str, platform: Platform) -> bool {
    if launch_runs_on_linux(shell, platform) {
        return command.len() <= LINUX_ARGUMENT_BYTE_LIMIT;
    }
    command_line_limit(&command_head(command), shell, platform)
        .is_none_or(|limit| process_command_line_length(command, &shell.to_lowercase()) <= limit)
}

/// `TypedLaunchInput`
#[derive(Clone, Copy)]
pub struct TypedLaunchInput<'a> {
    pub command: &'a str,
    pub shell: &'a str,
    /// Where a launcher file can go. `None` when the session has no folder.
    pub session_directory: Option<&'a str>,
    pub platform: Platform,
    /// What a `.cmd` starts, or `None` when it cannot be read.
    pub batch_shim_launch: &'a dyn Fn(&str) -> Option<BatchShimLaunch>,
    /// Variables a startup file of the shell may have changed, set again before the command.
    pub reassert_env: Option<&'a Environment>,
    /// Whether the user wrote the command, so what cmd acts on in it is meant.
    pub raw_command: bool,
}

/// `buildEnvReassertPrelude(env, shellName, platform)`
#[must_use]
pub fn build_env_reassert_prelude(
    env: Option<&Environment>,
    shell_name: &str,
    platform: Platform,
) -> String {
    let Some(env) = env.filter(|_| !platform.is_windows()) else {
        return String::new();
    };
    let fish = is_fish_shell(shell_name);
    if !fish
        && !["bash", "zsh", "sh", "dash", "ksh"].contains(&shell_program_name(shell_name).as_str())
    {
        return String::new();
    }
    env.iter()
        .filter(|(name, value)| is_variable_name(name) && !value.contains(['\r', '\n']))
        .map(|(name, value)| {
            let quoted = quote_multiline_arg(value, Some(shell_name), platform);
            if fish {
                format!("set -gx {name} {quoted}; ")
            } else {
                format!("export {name}={quoted}; ")
            }
        })
        .collect()
}

fn is_variable_name(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// How a start reaches its agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TypedLaunchRoute {
    /// The command is typed whole.
    Typed,
    /// The typed line runs a file that holds the command.
    Launcher,
    /// The program behind a `.cmd` is typed in its place.
    ShimDirect,
}

impl TypedLaunchRoute {
    /// The original's text for it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Typed => "typed",
            Self::Launcher => "launcher",
            Self::ShimDirect => "shim_direct",
        }
    }
}

/// A file to write before the line is typed. It holds the prompt, so only the user may read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Launcher {
    pub file_path: String,
    pub contents: String,
}

/// `TypedLaunch`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedLaunch {
    /// What is typed, without the Enter.
    pub typed_line: String,
    /// The bytes that takes, Enter included.
    pub typed_line_bytes: usize,
    pub launcher: Option<Launcher>,
    /// The `.cmd` nothing could get past. The typed line then only prints why.
    pub refused_shim_path: Option<String>,
    pub refused_for: Option<BatchShimRefusedFor>,
    pub route: TypedLaunchRoute,
    /// What the `.cmd` would have set, for the terminal's own environment.
    pub environment: Option<Environment>,
    /// What it would have taken away.
    pub unset: Option<Vec<String>>,
    /// Whether a long line goes through a `.cmd` that could not be read, because it still fits.
    pub through_unread_shim: bool,
}

impl TypedLaunch {
    fn typed(typed_line: String) -> Self {
        Self {
            typed_line_bytes: typed_line.len() + 1,
            typed_line,
            launcher: None,
            refused_shim_path: None,
            refused_for: None,
            route: TypedLaunchRoute::Typed,
            environment: None,
            unset: None,
            through_unread_shim: false,
        }
    }

    fn through_file(typed_line: String, launcher: Launcher) -> Self {
        Self {
            launcher: Some(launcher),
            route: TypedLaunchRoute::Launcher,
            ..Self::typed(typed_line)
        }
    }

    fn refused(typed_line: String, shim_path: &str, refused_for: BatchShimRefusedFor) -> Self {
        Self {
            refused_shim_path: Some(shim_path.to_owned()),
            refused_for: Some(refused_for),
            ..Self::typed(typed_line)
        }
    }

    /// Whether cmd still takes the line, typed through a `.cmd` nobody could read.
    fn fits_unread_shim(&self, input: &TypedLaunchInput<'_>) -> bool {
        !input.raw_command && js::length(&self.typed_line) < CMD_TYPED_LINE_BYTE_BUDGET
    }
}

/// What a refused start prints in its terminal.
const fn shim_refusal_text(refused_for: BatchShimRefusedFor) -> &'static str {
    match refused_for {
        BatchShimRefusedFor::TooLong => "The command line is too long.",
        BatchShimRefusedFor::CmdOperator => {
            "The agent launcher could not be read, so it was not started from this shell."
        }
    }
}

const CMD_OPERATORS: [char; 6] = ['<', '>', '&', '|', '^', '%'];
/// What PowerShell reads as a double quote.
const POWERSHELL_DOUBLE_QUOTES: [char; 4] = ['"', '\u{201C}', '\u{201D}', '\u{201E}'];

const fn powershell_escaped(character: char) -> char {
    match character {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        other => other,
    }
}

/// `shellArgumentValues(text, shellName)`: the arguments as the shell hands them on, or `None` for a quote
/// that never closes.
#[must_use]
pub fn shell_argument_values(text: &str, shell_name: &str) -> Option<Vec<String>> {
    let powershell = is_powershell_shell(shell_name);
    let mut values = Vec::new();
    let mut current: Option<String> = None;
    let mut rest = text.chars().peekable();
    while let Some(character) = rest.next() {
        if js::is_space(character) {
            values.extend(current.take());
            continue;
        }
        let value = current.get_or_insert_default();
        if powershell && POWERSHELL_DOUBLE_QUOTES.contains(&character) {
            loop {
                let inner = rest.next()?;
                if inner == '`'
                    && let Some(escaped) = rest.next()
                {
                    value.push(powershell_escaped(escaped));
                    continue;
                }
                // Two quotes in a row stand for one.
                let closes = POWERSHELL_DOUBLE_QUOTES.contains(&inner)
                    && rest
                        .next_if(|next| POWERSHELL_DOUBLE_QUOTES.contains(next))
                        .is_none();
                if closes {
                    break;
                }
                value.push(inner);
            }
        } else if character == '\'' {
            loop {
                let inner = rest.next()?;
                if inner != '\'' {
                    value.push(inner);
                } else if powershell && rest.next_if_eq(&'\'').is_some() {
                    value.push('\'');
                } else {
                    break;
                }
            }
        } else if !powershell && character == '"' {
            loop {
                match rest.next()? {
                    '"' => break,
                    '\\' => {
                        let escaped = rest.next_if(|next| ['"', '\\', '$', '`'].contains(next));
                        value.push(escaped.unwrap_or('\\'));
                    }
                    inner => value.push(inner),
                }
            }
        } else if character == if powershell { '`' } else { '\\' }
            && let Some(escaped) = rest.next()
        {
            value.push(if powershell {
                powershell_escaped(escaped)
            } else {
                escaped
            });
        } else {
            value.push(character);
        }
    }
    values.extend(current);
    Some(values)
}

/// `cmdWouldActOn(text, shellName)`: whether cmd, which a `.cmd` hands the arguments to, would read one of
/// them as its own syntax.
#[must_use]
pub fn cmd_would_act_on(text: &str, shell_name: &str) -> bool {
    let Some(values) = shell_argument_values(text, shell_name) else {
        return text.contains(CMD_OPERATORS);
    };
    // A shell quotes a value with a space in it, and inside quotes cmd still expands a percent.
    let quote_state_known = !values.iter().any(|value| value.contains('"'));
    values.iter().any(|value| {
        if quote_state_known && value.contains([' ', '\t']) {
            value.contains('%')
        } else {
            value.contains(CMD_OPERATORS)
        }
    })
}

/// `launchRefusal(input)`: why an agent cannot start with this command, asked before it has a terminal.
#[must_use]
pub fn launch_refusal(
    command: &str,
    shell: &str,
    platform: Platform,
    typed_launch: Option<&TypedLaunch>,
    shim_give_up_detail_of: impl FnOnce(&str) -> Option<BatchShimGiveUpDetail>,
) -> Option<AgentStartRefusedError> {
    if !command_fits_shell(command, shell, platform) {
        return Some(StartRefusal::CommandTooLong.into());
    }
    let typed_launch = typed_launch?;
    let shim_path = typed_launch.refused_shim_path.as_deref()?;
    let refusal = StartRefusal::BatchShimUnresolved {
        detail: shim_give_up_detail_of(shim_path)
            .unwrap_or_else(|| gave_up(BatchShimGiveUp::Unreadable)),
        refused_for: typed_launch
            .refused_for
            .unwrap_or(BatchShimRefusedFor::TooLong),
    };
    Some(refusal.into())
}

const fn gave_up(gave_up: BatchShimGiveUp) -> BatchShimGiveUpDetail {
    BatchShimGiveUpDetail {
        gave_up,
        ps1: None,
        shape: None,
        target: None,
        target_kind: None,
        variable: None,
        variable_name: None,
        launcher_arguments: None,
        launcher_starts: None,
        launcher_lines: None,
    }
}

/// The launcher file as the shell names it, or `None` when a WSL shell cannot reach it.
fn launcher_path_for_shell(file_path: &str, wsl_shell: Option<&WslShellSpec>) -> Option<String> {
    let Some(wsl_shell) = wsl_shell else {
        return Some(file_path.to_owned());
    };
    if let Some(inside) = parse_wsl_unc_path(file_path) {
        let same_distro = wsl_shell
            .distro
            .as_ref()
            .is_none_or(|distro| distro.to_lowercase() == inside.distro.to_lowercase());
        return same_distro.then_some(inside.linux_path);
    }
    (!is_unc_path(file_path)).then(|| to_wsl_path(file_path))
}

/// How a shell reads its launcher file.
struct LauncherForm {
    file_name: &'static str,
    before_path: &'static str,
    after_path: &'static str,
}

fn launcher_form_for(shell_name: &str) -> LauncherForm {
    let form = |file_name, before_path, after_path| LauncherForm {
        file_name,
        before_path,
        after_path,
    };
    if is_nushell_shell(shell_name) {
        return form("launch.nu", "source ", "");
    }
    if is_fish_shell(shell_name) {
        return form("launch.fish", "source ", "");
    }
    if is_powershell_shell(shell_name) {
        return form("launch.ps1", ". ", "");
    }
    if matches!(shell_program_name(shell_name).as_str(), "csh" | "tcsh") {
        return form("launch.csh", "source ", "");
    }
    form("launch.sh", "eval \"$(cat ", ")\"")
}

/// `launcherFilePath(shellName, sessionDirectory, platform)`
#[must_use]
pub fn launcher_file_path(shell_name: &str, session_directory: &str, platform: Platform) -> String {
    let form = launcher_form_for(&shell_name.to_lowercase());
    platform.join(&[session_directory, form.file_name])
}

/// The command with each `"^%"`, a percent as a typed cmd line needs it, as a plain percent again.
fn with_plain_percents(cmd_line: &str) -> String {
    let mut pieces = cmd_line.split("\"^%\"");
    let mut plain = pieces.next().unwrap_or_default().to_owned();
    for piece in pieces {
        // The quoting doubled the backslashes in front of its quote.
        let backslashes = plain.len() - plain.trim_end_matches('\\').len();
        plain.truncate(plain.len() - backslashes / 2);
        plain.push('%');
        plain.push_str(piece);
    }
    plain
}

/// A command as its program, without quotes, and everything after it.
#[must_use]
pub fn split_head(command: &str) -> (&str, &str) {
    for quote in ['"', '\''] {
        if let Some((head, rest)) = command
            .strip_prefix(quote)
            .and_then(|quoted| quoted.split_once(quote))
            && !head.is_empty()
        {
            return (head, rest);
        }
    }
    command.split_at(command.find(js::is_space).unwrap_or(command.len()))
}

fn shim_target_words(direct: &BatchShimLaunch, quote: impl Fn(&str) -> String) -> String {
    let mut words = vec![quote(&direct.program)];
    words.extend(direct.program_arguments.iter().flatten().cloned());
    words.extend(direct.script.as_deref().map(quote));
    words.join(" ")
}

fn quoted_for_batch(word: &str) -> String {
    format!("\"{}\"", word.replace('%', "%%"))
}

/// Arguments for a batch file. Every character cmd acts on is escaped, quotes too, so cmd is never inside one.
fn batch_arguments(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len() + 16);
    for character in text.chars() {
        match character {
            '^' | '&' | '|' | '<' | '>' | '(' | ')' | '"' => escaped.push('^'),
            '%' => escaped.push('%'),
            _ => {}
        }
        escaped.push(character);
    }
    escaped
}

/// The line that calls `launch.cmd`, for a command cmd cannot take typed.
fn cmd_launch(
    session_directory: &str,
    input: &TypedLaunchInput<'_>,
    prelude: &str,
    adapted: &str,
    full_launch: TypedLaunch,
) -> TypedLaunch {
    let plain = with_plain_percents(adapted);
    let (head, rest) = split_head(&plain);
    // A prompt can hold any character, so the file is read as UTF-8.
    let mut statements = vec!["@chcp 65001 >nul".to_owned()];
    let mut program = quoted_for_batch(head);
    let (mut environment, mut unset) = (None, None);
    if is_windows_batch_shim(head) {
        let Some(direct) = (input.batch_shim_launch)(head) else {
            if full_launch.fits_unread_shim(input) {
                return TypedLaunch {
                    through_unread_shim: true,
                    ..full_launch
                };
            }
            let refused_for = BatchShimRefusedFor::TooLong;
            let typed_line = format!("{prelude}echo {}", shim_refusal_text(refused_for));
            return TypedLaunch::refused(typed_line, head, refused_for);
        };
        if !direct.program.contains(['\\', '/']) {
            // The shim takes `.JS` away too, or a bare `node` could find a `node.js`.
            statements.push("@set \"PATHEXT=%PATHEXT:;.JS;=;%\"".to_owned());
        }
        program = shim_target_words(&direct, quoted_for_batch);
        (environment, unset) = (direct.environment, direct.unset);
    }
    statements.push(format!("@{program}{}", batch_arguments(rest)));
    let file_path = input.platform.join(&[session_directory, "launch.cmd"]);
    // `call` doubles a caret in the path, and then cannot find the file.
    let run = if file_path.contains('^') { "" } else { "call " };
    let typed_line = format!("{prelude}{run}{}", quote_cmd_executable(&file_path));
    let contents = format!("{}\r\n", statements.join("\r\n"));
    TypedLaunch {
        environment,
        unset,
        ..TypedLaunch::through_file(
            typed_line,
            Launcher {
                file_path,
                contents,
            },
        )
    }
}

/// A line under PowerShell or Git Bash on Windows, which has cmd's limits only when it runs a `.cmd`.
fn typed_past_batch_shim(
    input: &TypedLaunchInput<'_>,
    shell_name: &str,
    prelude: &str,
    full_launch: TypedLaunch,
) -> TypedLaunch {
    let (head, rest) = split_head(input.command);
    if !is_windows_batch_shim(head) {
        return full_launch;
    }
    let past_budget = full_launch.typed_line_bytes > CMD_TYPED_LINE_BYTE_BUDGET;
    if !past_budget && (input.raw_command || !cmd_would_act_on(rest, shell_name)) {
        return full_launch;
    }
    let Some(direct) = (input.batch_shim_launch)(head) else {
        if full_launch.fits_unread_shim(input) && !cmd_would_act_on(rest, shell_name) {
            return TypedLaunch {
                through_unread_shim: true,
                ..full_launch
            };
        }
        let refused_for = if past_budget {
            BatchShimRefusedFor::TooLong
        } else {
            BatchShimRefusedFor::CmdOperator
        };
        let sentence = quote_arg(
            shim_refusal_text(refused_for),
            Some(shell_name),
            input.platform,
        );
        return TypedLaunch::refused(format!("{prelude}echo {sentence}"), head, refused_for);
    };
    let words = shim_target_words(&direct, |word| {
        quote_multiline_arg(word, Some(shell_name), input.platform)
    });
    let command = adapt_command_for_shell(&format!("{words}{rest}"), shell_name, input.platform);
    TypedLaunch {
        route: TypedLaunchRoute::ShimDirect,
        environment: direct.environment,
        unset: direct.unset,
        ..TypedLaunch::typed(format!("{prelude}{command}"))
    }
}

/// `buildTypedLaunch(input)`
#[must_use]
pub fn build_typed_launch(input: &TypedLaunchInput<'_>) -> TypedLaunch {
    let platform = input.platform;
    let shell_name = input.shell.to_lowercase();
    let prelude = format!(
        "{}{}",
        build_spawn_clear_prelude(&shell_name),
        build_env_reassert_prelude(input.reassert_env, &shell_name, platform)
    );
    let adapted = adapt_command_for_shell(input.command, &shell_name, platform);
    let full_launch = TypedLaunch::typed(format!("{prelude}{adapted}"));
    if platform.is_windows() && is_cmd_shell(&shell_name) {
        return match input.session_directory {
            Some(directory) if full_launch.typed_line_bytes > CMD_TYPED_LINE_BYTE_BUDGET => {
                cmd_launch(directory, input, &prelude, &adapted, full_launch)
            }
            _ => full_launch,
        };
    }
    let wsl_shell = parse_wsl_shell_spec(input.shell);
    if platform.is_windows() && wsl_shell.is_none() {
        return typed_past_batch_shim(input, &shell_name, &prelude, full_launch);
    }
    if full_launch.typed_line_bytes <= TYPED_LINE_BYTE_BUDGET {
        return full_launch;
    }
    let Some(directory) = input.session_directory else {
        return full_launch;
    };
    let file_path = launcher_file_path(&shell_name, directory, platform);
    let Some(shell_path) = launcher_path_for_shell(&file_path, wsl_shell.as_ref()) else {
        return full_launch;
    };
    let form = launcher_form_for(&shell_name);
    let quoted_path = quote_multiline_arg(&shell_path, Some(&shell_name), platform);
    let typed_line = format!(
        "{prelude}{}{quoted_path}{}",
        form.before_path, form.after_path
    );
    let contents = format!("{adapted}\n");
    TypedLaunch::through_file(
        typed_line,
        Launcher {
            file_path,
            contents,
        },
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use kangentic_port_fixtures::load;
    use serde::Deserialize;
    use serde_json::{Value, json};

    use super::*;
    use crate::testing::recorded_form;
    use crate::testing::text::{expand, fold_all};

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    /// The setup knows the app's lines by how they begin, and they are written here.
    #[test]
    fn the_history_setup_knows_both_forms_of_an_agents_line() {
        let [.., setup] = crate::spawn::pty_spawn::KEEP_AGENT_LINES_OUT_OF_HISTORY;
        for shell in ["powershell.exe", "pwsh"] {
            let clear = build_spawn_clear_prelude(shell);
            let direct = adapt_command_for_shell("", shell, Platform::Windows);
            assert!(
                setup.contains(&format!("-clike '{clear}{direct}*'")),
                "{shell}"
            );
            let form = launcher_form_for(shell);
            let from_file = format!("-clike '{clear}{}*{}*'", form.before_path, form.file_name);
            assert!(setup.contains(&from_file), "{shell}");
        }
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Direct {
        program: String,
        program_arguments: Option<Vec<String>>,
        script: Option<String>,
        environment: Option<Environment>,
        unset: Option<Vec<String>>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Recorded {
        command: String,
        shell: String,
        platform: Platform,
        session_directory: Option<String>,
        direct: Option<Direct>,
        reassert_env: Option<Environment>,
        #[serde(default)]
        raw_command: bool,
        give_up: Option<Value>,
    }

    impl Recorded {
        fn direct(&self) -> Option<BatchShimLaunch> {
            let direct = self.direct.as_ref()?;
            Some(BatchShimLaunch {
                program: direct.program.clone(),
                program_arguments: direct.program_arguments.clone(),
                script: direct.script.clone(),
                environment: direct.environment.clone(),
                unset: direct.unset.clone(),
            })
        }

        /// The recorder fills in `node_path` where a case says nothing.
        fn give_up(&self, says_nothing: bool) -> Option<BatchShimGiveUpDetail> {
            use kangentic_agent_common::agent::cli::npm_shim_target::{
                BatchShimPs1Refusal, BatchShimShape,
            };
            let mut detail = gave_up(BatchShimGiveUp::NodePath);
            if says_nothing {
                return Some(detail);
            }
            let given = self.give_up.as_ref()?;
            let read = |name: &str| given.get(name).cloned();
            detail.gave_up = serde_json::from_value(read("gaveUp")?).unwrap();
            detail.shape =
                read("shape").map(|shape| serde_json::from_value::<BatchShimShape>(shape).unwrap());
            detail.ps1 =
                read("ps1").map(|ps1| serde_json::from_value::<BatchShimPs1Refusal>(ps1).unwrap());
            Some(detail)
        }
    }

    #[test]
    fn types_a_launch_as_the_original() {
        for case in load(CRATE, "typed-launch") {
            let recorded: Recorded = case.argument(0);
            let says_nothing = case.raw_argument(0).unwrap().get("giveUp").is_none();
            let command = expand(&recorded.command);
            let directory = recorded.session_directory.as_deref().map(expand);
            let seen = RefCell::new(Vec::new());
            let built = build_typed_launch(&TypedLaunchInput {
                command: &command,
                shell: &recorded.shell,
                session_directory: directory.as_deref(),
                platform: recorded.platform,
                batch_shim_launch: &|shim_path| {
                    seen.borrow_mut().push(shim_path.to_owned());
                    recorded.direct()
                },
                reassert_env: recorded.reassert_env.as_ref(),
                raw_command: recorded.raw_command,
            });
            let refusal = |launch: Option<&TypedLaunch>| {
                launch_refusal(&command, &recorded.shell, recorded.platform, launch, |_| {
                    recorded.give_up(says_nothing)
                })
                .as_ref()
                .map(recorded_form)
            };
            case.assert_returns(&fold_all(json!({
                "built": built,
                "seen": seen.borrow().clone(),
                "refusal": refusal(Some(&built)),
                "withoutLaunch": refusal(None),
            })));
        }
    }

    #[test]
    fn puts_the_launcher_where_the_original_does() {
        for case in load(CRATE, "launcher-file-path") {
            let (shell, directory): (String, String) = (case.argument(0), case.argument(1));
            case.assert_returns(&launcher_file_path(&shell, &directory, case.argument(2)));
        }
    }

    #[test]
    fn limits_a_command_line_as_the_original() {
        #[derive(Deserialize)]
        struct Input {
            program: String,
            shell: String,
            platform: Platform,
        }
        for case in load(CRATE, "command-line-limit") {
            let input: Input = case.argument(0);
            case.assert_returns(&command_line_limit(
                &input.program,
                &input.shell,
                input.platform,
            ));
        }
        for case in load(CRATE, "command-fits-shell") {
            let (command, shell): (String, String) = (case.argument(0), case.argument(1));
            case.assert_returns(&command_fits_shell(
                &expand(&command),
                &shell,
                case.argument(2),
            ));
        }
    }

    #[test]
    fn sets_variables_again_as_the_original() {
        for case in load(CRATE, "env-reassert-prelude") {
            let (env, shell): (Option<Environment>, String) = (case.argument(0), case.argument(1));
            case.assert_returns(&build_env_reassert_prelude(
                env.as_ref(),
                &shell,
                case.argument(2),
            ));
        }
    }

    #[test]
    fn reads_arguments_as_the_original() {
        for case in load(CRATE, "shell-argument-values") {
            let (text, shell): (String, String) = (case.argument(0), case.argument(1));
            case.assert_returns(&json!([
                shell_argument_values(&text, &shell),
                cmd_would_act_on(&text, &shell)
            ]));
        }
    }

    #[test]
    fn writes_the_route_the_same_in_a_tag_and_in_json() {
        use TypedLaunchRoute::{Launcher, ShimDirect, Typed};
        for route in [Typed, Launcher, ShimDirect] {
            assert_eq!(json!(route), json!(route.as_str()));
        }
    }
}
