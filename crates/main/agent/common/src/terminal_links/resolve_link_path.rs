//! `resolve-link-path.ts`: a printed path as this computer can open it. A path to another computer is refused,
//! because only looking at it would send this user's name there.

use std::sync::LazyLock;

use kangentic_shared_types::StoredCliTarget;

use crate::Platform;
use crate::agent::cli::cli_target::{WslTags, drive_mount_to_windows_path, linux_path_on_share};
use crate::js_regex::JsRegex;
use crate::shared::paths::{is_unc_path, parse_wsl_unc_path};
use kangentic_shared_domain::js::length;
use kangentic_shared_domain::terminal::MAX_PRINTED_PATH_LENGTH;

/// `LinkPathPlace`: where a session's paths are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkPathPlace {
    Local,
    /// The distro is missing when only the default one is meant.
    Wsl {
        distro: Option<String>,
    },
}

/// `SessionLinkFacts`
#[derive(Debug, Clone, PartialEq)]
pub struct SessionLinkFacts {
    pub shell: String,
    pub command_cwd: String,
    pub cli_target: Option<StoredCliTarget>,
    pub runs_on_remote_server: bool,
}

/// `linkPlaceOfSession(facts)`: `None` for a session whose paths are on another computer.
#[must_use]
pub fn link_place_of_session(
    facts: &SessionLinkFacts,
    tags: &dyn WslTags,
) -> Option<LinkPathPlace> {
    if facts.runs_on_remote_server {
        return None;
    }
    match &facts.cli_target {
        Some(StoredCliTarget::StoredWslCliTarget(target)) => {
            return Some(LinkPathPlace::Wsl {
                distro: Some(target.distro.clone()),
            });
        }
        Some(StoredCliTarget::StoredSshCliTarget(_)) => return None,
        None => {}
    }
    let Some(shell) = tags.parse_wsl_shell_spec(&facts.shell) else {
        return Some(LinkPathPlace::Local);
    };
    let of_folder = || parse_wsl_unc_path(&facts.command_cwd).map(|folder| folder.distro);
    Some(LinkPathPlace::Wsl {
        distro: shell.distro.or_else(of_folder),
    })
}

/// `ResolveLinkPathInput`
#[derive(Debug, Clone, Copy)]
pub struct ResolveLinkPathInput<'a> {
    pub place: &'a LinkPathPlace,
    pub cwd: &'a str,
    pub home_directory: &'a str,
    pub platform: Platform,
}

macro_rules! js_pattern {
    ($name:ident, $source:literal) => {
        static $name: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new($source, ""));
    };
}
js_pattern!(DEVICE_PATH, r"^[\\/]{2}[?.][\\/]");
js_pattern!(TWO_SLASHES, r"^[\\/]{2}");
js_pattern!(DRIVE_PATH, r"^[A-Za-z]:[\\/]");
js_pattern!(HOME_PATH, r"^~[\\/]");
js_pattern!(GIT_BASH_DRIVE, r"^\/([A-Za-z])(?:\/(.*))?$");

/// The distro's name, when it has one. The original counts an empty name as none here.
fn named(distro: Option<&String>) -> Option<&str> {
    distro
        .map(String::as_str)
        .filter(|distro| !distro.is_empty())
}

/// `isReachableResolvedPath(resolved, place, platform)`: a share only of the session's own distro.
fn is_reachable(resolved: &str, place: &LinkPathPlace, platform: Platform) -> bool {
    if !platform.is_windows() || !is_unc_path(resolved) && !DEVICE_PATH.is_match(resolved) {
        return true;
    }
    let LinkPathPlace::Wsl { distro } = place else {
        return false;
    };
    let (Some(distro), Some(inside)) = (named(distro.as_ref()), parse_wsl_unc_path(resolved))
    else {
        return false;
    };
    inside.distro.to_lowercase() == distro.to_lowercase()
}

/// `linuxPathOnHost(linuxPath, distro)`
fn linux_path_on_host(linux_path: &str, distro: &str) -> String {
    linux_path_on_share(linux_path, &format!(r"\\wsl.localhost\{distro}"))
}

/// `resolveLinkPath(printedPath, input)`
#[must_use]
pub fn resolve_link_path(printed_path: &str, input: ResolveLinkPathInput<'_>) -> Option<String> {
    if printed_path.is_empty()
        || length(printed_path) > MAX_PRINTED_PATH_LENGTH
        || printed_path.contains('\0')
    {
        return None;
    }
    let ResolveLinkPathInput {
        place,
        cwd,
        home_directory,
        platform,
    } = input;
    let paths = if platform.is_windows() {
        Platform::Windows
    } else {
        Platform::Linux
    };
    let resolved = match place {
        LinkPathPlace::Wsl { distro } => resolve_in_wsl(printed_path, named(distro.as_ref()), cwd)?,
        LinkPathPlace::Local if platform.is_windows() => {
            resolve_on_windows(printed_path, cwd, home_directory)?
        }
        LinkPathPlace::Local => match printed_path.strip_prefix("~/") {
            Some(rest) => paths.join(&[home_directory, rest]),
            None => paths.resolve(&[cwd, printed_path]),
        },
    };
    let paths = if is_unc_path(&resolved) {
        Platform::Windows
    } else {
        paths
    };
    let normalized = paths.normalize(&resolved);
    is_reachable(&normalized, place, platform).then_some(normalized)
}

/// `resolveOnWindows(printedPath, cwd, homeDirectory)`
fn resolve_on_windows(printed_path: &str, cwd: &str, home_directory: &str) -> Option<String> {
    let windows = Platform::Windows;
    if TWO_SLASHES.is_match(printed_path) {
        return None;
    }
    if DRIVE_PATH.is_match(printed_path) {
        return Some(printed_path.to_owned());
    }
    if HOME_PATH.is_match(printed_path) {
        return Some(windows.join(&[home_directory, &printed_path[2..]]));
    }
    if let Some(found) = GIT_BASH_DRIVE.captures(printed_path) {
        let drive = found.get(1)?.as_str().to_uppercase();
        let rest = found.get(2).map_or("", |rest| rest.as_str());
        return Some(windows.join(&[&format!(r"{drive}:\"), rest]));
    }
    if printed_path.starts_with(['\\', '/']) {
        return None;
    }
    Some(windows.resolve(&[cwd, printed_path]))
}

/// `resolveInWsl(printedPath, place, cwd)`
fn resolve_in_wsl(printed_path: &str, distro: Option<&str>, cwd: &str) -> Option<String> {
    if TWO_SLASHES.is_match(printed_path) {
        return parse_wsl_unc_path(printed_path).map(|_| printed_path.to_owned());
    }
    if DRIVE_PATH.is_match(printed_path) {
        return Some(printed_path.to_owned());
    }
    if printed_path.starts_with('~') {
        return None;
    }
    if printed_path.starts_with('/') {
        let linux_path = Platform::Linux.normalize(printed_path);
        return drive_mount_to_windows_path(&linux_path)
            .or_else(|| Some(linux_path_on_host(&linux_path, distro?)));
    }
    if let Some(folder) = parse_wsl_unc_path(cwd) {
        let linux_path = Platform::Linux.resolve(&[&folder.linux_path, printed_path]);
        return Some(linux_path_on_host(&linux_path, distro?));
    }
    Some(Platform::Windows.resolve(&[cwd, printed_path]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::fake_wsl::TestTags;
    use kangentic_port_fixtures::load;
    use serde_json::{Value, json};

    fn place_json(place: &LinkPathPlace) -> Value {
        match place {
            LinkPathPlace::Local => json!({ "kind": "local" }),
            LinkPathPlace::Wsl { distro } => json!({ "kind": "wsl", "distro": distro }),
        }
    }

    #[test]
    fn resolves_each_printed_path_as_the_original() {
        for platform in [Platform::Windows, Platform::Linux, Platform::MacOs] {
            for case in load(env!("CARGO_MANIFEST_DIR"), "link-paths") {
                let recorded: Platform = case.argument(3);
                if recorded != platform {
                    continue;
                }
                let place: Value = case.argument(1);
                let place = if place["kind"] == "local" {
                    LinkPathPlace::Local
                } else {
                    LinkPathPlace::Wsl {
                        distro: place["distro"].as_str().map(str::to_owned),
                    }
                };
                let home_directory = if platform.is_windows() {
                    r"C:\Users\dev"
                } else {
                    "/home/dev"
                };
                let input = ResolveLinkPathInput {
                    place: &place,
                    cwd: &case.argument::<String>(2),
                    home_directory,
                    platform,
                };
                case.assert_returns(&resolve_link_path(&case.argument::<String>(0), input));
            }
        }
    }

    #[test]
    fn finds_the_place_of_a_session_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "link-places") {
            let facts = SessionLinkFacts {
                shell: case.argument(0),
                command_cwd: case.argument(1),
                cli_target: case.argument(2),
                runs_on_remote_server: case.argument(3),
            };
            let place = link_place_of_session(&facts, &TestTags);
            case.assert_returns(&place.as_ref().map(place_json));
        }
    }
}
