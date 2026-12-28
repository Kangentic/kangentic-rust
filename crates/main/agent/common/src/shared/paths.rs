//! `paths.ts`: how a path is written for each shell.

use std::sync::LazyLock;

use regex::{Captures, Regex};

use kangentic_shared_domain::js::SPACE;
use kangentic_shared_domain::utils::{
    escape_for_double_quoted_shell, escape_percent_for_cmd, is_bare_shell_token, quote_for_fish,
    quote_for_nushell,
};
pub use kangentic_shared_domain::utils::{
    is_cmd_shell, is_fish_shell, is_nushell_shell, is_powershell_shell, is_unix_like_shell,
    sanitize_for_pty,
};

use crate::{Platform, pattern};

/// `toForwardSlash(p)`
#[must_use]
pub fn to_forward_slash(path: &str) -> String {
    path.replace('\\', "/")
}

/// `resolveForwardSlash(p)`
#[must_use]
pub fn resolve_forward_slash(path: &str, platform: Platform) -> String {
    to_forward_slash(&platform.resolve(&[path]))
}

/// `isSamePath(left, right)`: by their text, and in any case on Windows. Links are not followed.
#[must_use]
pub fn is_same_path(left: &str, right: &str, platform: Platform) -> bool {
    let normalize = |path: &str| {
        let resolved = platform.resolve(&[path]);
        if platform.is_windows() {
            resolved.to_lowercase()
        } else {
            resolved
        }
    };
    normalize(left) == normalize(right)
}

/// `isUncPath(p)`: whether a path starts with two slashes, of either kind, and a name.
#[must_use]
pub fn is_unc_path(path: &str) -> bool {
    let mut characters = path.chars();
    let mut is_slash = || {
        characters
            .next()
            .map(|character| matches!(character, '\\' | '/'))
    };
    (is_slash(), is_slash(), is_slash()) == (Some(true), Some(true), Some(false))
}

/// A path inside a WSL distro.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WslUncPath {
    pub distro: String,
    pub linux_path: String,
}

static WSL_UNC_PATH: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"^[\\/]{2}(?i-u:wsl\$|wsl\.localhost)[\\/]+([^\\/]+)(?:[\\/]+([^\n\r\x{2028}\x{2029}]*))?$",
    )
});
static SLASHES: LazyLock<Regex> = LazyLock::new(|| pattern(r"[\\/]+"));

/// `parseWslUncPath(p)`: the distro and the Linux path that `\\wsl.localhost\<distro>\...` names.
#[must_use]
pub fn parse_wsl_unc_path(path: &str) -> Option<WslUncPath> {
    let found = WSL_UNC_PATH.captures(path)?;
    let rest = found.get(2).map_or("", |rest| rest.as_str());
    let rest = SLASHES.replace_all(rest, "/");
    Some(WslUncPath {
        distro: found[1].to_owned(),
        linux_path: format!("/{}", rest.strip_suffix('/').unwrap_or(&rest)),
    })
}

/// `replacePathPrefix(target, oldPrefix, newPrefix)`: the path moved along with the folder it is in, or `None`
/// when it is not in that folder.
///
/// Kept from the original: a name that starts with two dots, such as `..notes`, counts as outside.
#[must_use]
pub fn replace_path_prefix(
    target: &str,
    old_prefix: &str,
    new_prefix: &str,
    platform: Platform,
) -> Option<String> {
    let relative = platform.relative(old_prefix, target);
    if relative.is_empty() {
        return Some(new_prefix.to_owned());
    }
    let outside = relative.starts_with("..") || platform.is_absolute(&relative);
    (!outside).then(|| platform.join(&[new_prefix, &relative]))
}

static DRIVE_PATH: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^([A-Za-z]):([^\n\r\x{2028}\x{2029}]*)"));

/// The path with its drive written as a folder, such as `/c`. A path with no drive stays as it is.
fn with_drive_folder(windows_path: &str, before_drive: &str) -> String {
    DRIVE_PATH
        .replace(windows_path, |found: &Captures<'_>| {
            let drive = found[1].to_lowercase();
            format!("{before_drive}/{drive}{}", to_forward_slash(&found[2]))
        })
        .into_owned()
}

/// `toGitBashPath(windowsPath)`: `C:\work` is `/c/work`.
#[must_use]
pub fn to_git_bash_path(windows_path: &str) -> String {
    if is_unc_path(windows_path) {
        return to_forward_slash(windows_path);
    }
    with_drive_folder(windows_path, "")
}

/// `toWslPath(windowsPath)`: `C:\work` is `/mnt/c/work`, and a path inside a distro is the distro's own.
#[must_use]
pub fn to_wsl_path(windows_path: &str) -> String {
    if let Some(inside) = parse_wsl_unc_path(windows_path) {
        return inside.linux_path;
    }
    if is_unc_path(windows_path) {
        return to_forward_slash(windows_path);
    }
    with_drive_folder(windows_path, "/mnt")
}

/// `buildSpawnClearPrelude(shellName)`: what clears the screen before an agent's command, in that shell.
#[must_use]
pub fn build_spawn_clear_prelude(shell_name: &str) -> &'static str {
    if is_powershell_shell(shell_name) {
        "Clear-Host; "
    } else if is_cmd_shell(shell_name) {
        "cls & "
    } else {
        "clear; "
    }
}

/// `adaptCommandForShell(cmd, shellName, platform)`: the command as that shell starts it.
#[must_use]
pub fn adapt_command_for_shell(command: &str, shell_name: &str, platform: Platform) -> String {
    let shell = shell_name.to_lowercase();
    if is_nushell_shell(&shell) {
        return if command.starts_with(['"', '\'']) {
            format!("^{command}")
        } else {
            command.to_owned()
        };
    }
    if is_powershell_shell(&shell) {
        return format!("& {command}");
    }
    if platform.is_windows() && is_unix_like_shell(&shell) {
        return convert_windows_exe_path(command, shell.starts_with("wsl"));
    }
    command.to_owned()
}

/// `quoteArgKeepsNewlines(shell)`: whether [`quote_multiline_arg`] keeps line breaks for the shell.
#[must_use]
pub fn quote_arg_keeps_newlines(shell: Option<&str>) -> bool {
    shell.is_some_and(|shell| !is_cmd_shell(shell))
}

/// `quoteArg(arg, shell)`: an argument in the shell's quotes, on one line. With no shell it is one of the
/// platform's own.
#[must_use]
pub fn quote_arg(argument: &str, shell: Option<&str>, platform: Platform) -> String {
    quote(argument, shell, false, platform)
}

/// `quoteArg(arg, shell, { multiline: true })`: [`quote_arg`] that keeps line breaks where the shell can.
#[must_use]
pub fn quote_multiline_arg(argument: &str, shell: Option<&str>, platform: Platform) -> String {
    quote(argument, shell, true, platform)
}

fn quote(argument: &str, shell: Option<&str>, multiline: bool, platform: Platform) -> String {
    if argument == "--" && shell.is_some_and(is_powershell_shell) {
        return "\"--\"".to_owned();
    }
    if is_bare_shell_token(argument) {
        return argument.to_owned();
    }
    let source = |keeps_lines: bool| {
        if keeps_lines {
            argument.to_owned()
        } else {
            sanitize_for_pty(argument)
        }
    };
    // The original reads an empty name as no shell, but not where it asks whether line breaks are kept.
    let named = shell.filter(|shell| !shell.is_empty());
    if named.is_some_and(is_nushell_shell) {
        return quote_for_nushell(&source(multiline));
    }
    if named.is_some_and(is_fish_shell) {
        return quote_for_fish(&source(multiline));
    }
    let keeps_lines = multiline && quote_arg_keeps_newlines(shell);
    let source = source(keeps_lines);
    if named.map_or(platform.is_windows(), |shell| !is_unix_like_shell(shell)) {
        let is_cmd = named.is_some_and(is_cmd_shell);
        let mut escaped = escape_for_double_quoted_shell(&source, is_cmd);
        if is_cmd {
            escaped = escape_percent_for_cmd(&escaped);
        }
        if keeps_lines {
            escaped = escaped
                .replace("\r\n", "`n")
                .replace(['\n', '\r'], "`n")
                .replace('\t', "`t");
        }
        return format!("\"{escaped}\"");
    }
    format!("'{}'", source.replace('\'', r"'\''"))
}

/// The path at the start of a command, for each way it can be quoted: the pattern of a network path, the
/// pattern of a drive path, and the quote.
static COMMAND_HEADS: LazyLock<[(Regex, Regex, &str); 3]> = LazyLock::new(|| {
    let not_space = SPACE.replacen('[', "[^", 1);
    let head = |quote: &'static str, inside: &str| {
        (
            pattern(&format!(r"^{quote}(\\\\{inside}+){quote}")),
            pattern(&format!(r"^{quote}([A-Za-z]:\\{inside}*){quote}")),
            quote,
        )
    };
    [head("\"", "[^\"]"), head("'", "[^']"), head("", &not_space)]
});

/// `convertWindowsExePath(cmd, isWsl)`: the program a command starts with, written for Git Bash or for WSL.
/// The arguments stay as they are.
#[must_use]
pub fn convert_windows_exe_path(command: &str, is_wsl: bool) -> String {
    for (network, drive, quote) in COMMAND_HEADS.iter() {
        if !command.starts_with(quote) {
            continue;
        }
        let is_network = command[quote.len()..].starts_with(r"\\");
        let head = if is_network { network } else { drive };
        return head
            .replace(command, |found: &Captures<'_>| {
                let path = &found[1];
                let converted = if is_network {
                    let inside = if is_wsl {
                        parse_wsl_unc_path(path)
                    } else {
                        None
                    };
                    inside.map_or_else(|| to_forward_slash(path), |inside| inside.linux_path)
                } else if is_wsl {
                    to_wsl_path(path)
                } else {
                    to_git_bash_path(path)
                };
                format!("{quote}{converted}{quote}")
            })
            .into_owned();
    }
    command.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn writes_a_path_for_each_shell_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "shell-paths") {
            let path: String = case.argument(0);
            case.assert_returns(&(
                to_forward_slash(&path),
                is_unc_path(&path),
                parse_wsl_unc_path(&path),
                to_git_bash_path(&path),
                to_wsl_path(&path),
            ));
        }
    }

    #[test]
    fn converts_the_program_of_a_command_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "convert-windows-exe-path") {
            let command: String = case.argument(0);
            case.assert_returns(&(
                convert_windows_exe_path(&command, false),
                convert_windows_exe_path(&command, true),
            ));
        }
    }

    #[test]
    fn quotes_arguments_and_adapts_commands_as_the_original() {
        for platform in [Platform::Windows, Platform::Linux] {
            for case in load(env!("CARGO_MANIFEST_DIR"), &format!("quote-arg-{platform}")) {
                let shell: Option<String> = case.argument(0);
                let shell = shell.as_deref();
                let arguments: Vec<String> = case.argument(1);
                let quoted: Vec<_> = arguments
                    .iter()
                    .map(|argument| {
                        (
                            quote_arg(argument, shell, platform),
                            quote_multiline_arg(argument, shell, platform),
                        )
                    })
                    .collect();
                case.assert_returns(&(quote_arg_keeps_newlines(shell), quoted));
            }
            for case in load(
                env!("CARGO_MANIFEST_DIR"),
                &format!("adapt-command-{platform}"),
            ) {
                let shell: String = case.argument(0);
                let commands: Vec<String> = case.argument(1);
                let adapted = commands.iter();
                let adapted =
                    adapted.map(|command| adapt_command_for_shell(command, &shell, platform));
                case.assert_returns(&(
                    build_spawn_clear_prelude(&shell),
                    adapted.collect::<Vec<_>>(),
                ));
            }
        }
    }

    #[test]
    fn compares_and_moves_paths_as_the_original_on_each_platform() {
        for platform in [Platform::Windows, Platform::Linux] {
            for case in load(
                env!("CARGO_MANIFEST_DIR"),
                &format!("path-pairs-{platform}"),
            ) {
                let (left, right): (String, String) = (case.argument(0), case.argument(1));
                case.assert_returns(&(
                    is_same_path(&left, &right, platform),
                    resolve_forward_slash(&left, platform),
                    replace_path_prefix(&left, &right, &case.argument::<String>(2), platform),
                ));
            }
        }
    }
}
