//! `paths.ts`: how a path is written for each shell.

use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::js::SPACE;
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
    let mut is_slash = || characters.next().map(|character| matches!(character, '\\' | '/'));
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
    pattern(r"^[\\/]{2}(?i-u:wsl\$|wsl\.localhost)[\\/]+([^\\/]+)(?:[\\/]+([^\n\r\x{2028}\x{2029}]*))?$")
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

static DRIVE_PATH: LazyLock<Regex> = LazyLock::new(|| pattern(r"^([A-Za-z]):([^\n\r\x{2028}\x{2029}]*)"));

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
                    let inside = if is_wsl { parse_wsl_unc_path(path) } else { None };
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
    fn compares_and_moves_paths_as_the_original_on_each_platform() {
        for platform in [Platform::Windows, Platform::Linux] {
            for case in load(env!("CARGO_MANIFEST_DIR"), &format!("path-pairs-{platform}")) {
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
