//! `cli-target.ts`: where a CLI runs when it is not on this computer, and how a path is written there.
//!
//! A place is a WSL distro or a host reached over SSH. No place, a `None`, is this computer.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use indexmap::IndexMap;
use serde_json::Value;

use kangentic_shared_types::{
    StoredCliTarget, StoredSshCliTarget, StoredSshCliTargetKind, StoredSshCliTargetRoot,
    StoredWslCliTarget, StoredWslCliTargetKind,
};

use crate::Platform;
use crate::agent::host_files::{HostCommandRequest, PlaceFiles};
use crate::agent::wsl_distro::{
    NetworkingMode, WSL_ENV_KEYS, WslDistroFacts, WslDistros, WslFactsError,
};
use crate::js_regex::JsRegex;
use crate::process::NodeError;
use crate::shared::child_env::{
    Environment, child_process_env_over, process_environment, variable,
};
use crate::shared::paths::{parse_wsl_unc_path, to_forward_slash, to_wsl_path};
use crate::utility_process::off_main_cli::OffMain;
use crate::utility_process::off_main_exec::{ExecError, ExecOptions, ExecOutput};
use kangentic_shared_domain::js::{first_units, is_space, length};

/// `WslCliPlace`
#[derive(Debug, Clone, PartialEq)]
pub struct WslCliPlace {
    pub distro: String,
    pub facts: WslDistroFacts,
    pub linux_cli_path: Option<String>,
}

/// A folder of this computer and the host's folder it stands for.
pub type SshRoot = StoredSshCliTargetRoot;

/// `SshCliPlace`
#[derive(Debug, Clone, PartialEq)]
pub struct SshCliPlace {
    pub host_id: String,
    /// The user's home on the host.
    pub home: String,
    pub shell_name: String,
    /// This computer's folder that stands in for the host's home, or an empty text.
    pub local_home: String,
    pub roots: Vec<SshRoot>,
    pub linux_cli_path: Option<String>,
    /// Missing for a place read back from a session's row.
    pub files: Option<PlaceFiles>,
}

/// `CliPlace`
#[derive(Debug, Clone, PartialEq)]
pub enum CliPlace {
    Wsl(WslCliPlace),
    Ssh(SshCliPlace),
}

impl CliPlace {
    /// `isWslPlace(place)`
    #[must_use]
    pub const fn is_wsl(&self) -> bool {
        matches!(self, Self::Wsl(_))
    }

    /// `isSshPlace(place)`
    #[must_use]
    pub const fn is_ssh(&self) -> bool {
        matches!(self, Self::Ssh(_))
    }

    /// The CLI's own path in the place.
    #[must_use]
    pub fn linux_cli_path(&self) -> Option<&str> {
        match self {
            Self::Wsl(place) => place.linux_cli_path.as_deref(),
            Self::Ssh(place) => place.linux_cli_path.as_deref(),
        }
    }
}

/// `CliTarget`: a place and the CLI in it.
#[derive(Debug, Clone, PartialEq)]
pub struct CliTarget {
    place: CliPlace,
    linux_cli_path: String,
}

impl CliTarget {
    #[must_use]
    pub fn new(mut place: CliPlace, linux_cli_path: impl Into<String>) -> Self {
        let linux_cli_path = linux_cli_path.into();
        match &mut place {
            CliPlace::Wsl(place) => place.linux_cli_path = Some(linux_cli_path.clone()),
            CliPlace::Ssh(place) => place.linux_cli_path = Some(linux_cli_path.clone()),
        }
        Self {
            place,
            linux_cli_path,
        }
    }

    #[must_use]
    pub const fn place(&self) -> &CliPlace {
        &self.place
    }

    #[must_use]
    pub fn linux_cli_path(&self) -> &str {
        &self.linux_cli_path
    }
}

/// The path without the slashes at its end. A path that is only a slash stays.
fn without_last_slashes(path: &str) -> String {
    static LAST_SLASHES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"(.)\/+$", ""));
    match LAST_SLASHES.captures(path).and_then(|found| found.get(1)) {
        Some(before) => path[..before.end()].to_owned(),
        None => path.to_owned(),
    }
}

/// `normalizedLocal(localPath)`
fn normalized_local(local_path: &str) -> String {
    normalized_host(&to_forward_slash(local_path))
}

/// `comparableLocal(localPath)`
fn comparable_local(local_path: &str, platform: Platform) -> String {
    let normalized = normalized_local(local_path);
    if platform.is_windows() {
        normalized.to_lowercase()
    } else {
        normalized
    }
}

/// `normalizedHost(hostPath)`
fn normalized_host(host_path: &str) -> String {
    without_last_slashes(&Platform::Linux.normalize(host_path))
}

/// The root whose key is the longest one the candidate is in.
fn longest_root<'roots>(
    roots: &'roots [SshRoot],
    candidate: &str,
    key_of: impl Fn(&SshRoot) -> String,
) -> Option<&'roots SshRoot> {
    let mut best: Option<(&SshRoot, usize)> = None;
    for root in roots {
        let root_key = key_of(root);
        let is_inside = candidate
            .strip_prefix(&root_key)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        let root_length = length(&root_key);
        if is_inside && best.is_none_or(|(_, longest)| root_length > longest) {
            best = Some((root, root_length));
        }
    }
    best.map(|(root, _)| root)
}

/// `longestRoot(roots, 'local', candidate)`
fn longest_local_root<'roots>(
    roots: &'roots [SshRoot],
    local_path: &str,
    platform: Platform,
) -> Option<&'roots SshRoot> {
    longest_root(roots, &comparable_local(local_path, platform), |root| {
        comparable_local(&root.local, platform)
    })
}

/// `longestRoot(roots, 'host', candidate)`
fn longest_host_root<'roots>(roots: &'roots [SshRoot], host_path: &str) -> Option<&'roots SshRoot> {
    longest_root(roots, &normalized_host(host_path), |root| {
        normalized_host(&root.host)
    })
}

/// `text.slice(prefix.length)`
fn after_length_of<'text>(text: &'text str, prefix: &str) -> &'text str {
    &text[first_units(text, length(prefix)).len()..]
}

/// `localPathToHost(localPath, roots)`. A path in no root only has its slashes turned.
#[must_use]
pub fn local_path_to_host(local_path: &str, roots: &[SshRoot], platform: Platform) -> String {
    let normalized = normalized_local(local_path);
    let Some(best) = longest_local_root(roots, local_path, platform) else {
        return normalized;
    };
    let rest = after_length_of(&normalized, &normalized_local(&best.local));
    format!("{}{rest}", normalized_host(&best.host))
}

/// `isUnderLocalRoot(localPath, roots)`
#[must_use]
pub fn is_under_local_root(local_path: &str, roots: &[SshRoot], platform: Platform) -> bool {
    longest_local_root(roots, local_path, platform).is_some()
}

/// `isUnderHostRoot(hostPath, roots)`
#[must_use]
pub fn is_under_host_root(host_path: &str, roots: &[SshRoot]) -> bool {
    longest_host_root(roots, host_path).is_some()
}

/// `rootPathToHost(localPath, place)`: `None` for a root itself, and for a path in none.
#[must_use]
pub fn root_path_to_host(
    local_path: &str,
    place: &SshCliPlace,
    platform: Platform,
) -> Option<String> {
    let root = longest_local_root(&place.roots, local_path, platform)?;
    let is_root = comparable_local(local_path, platform) == comparable_local(&root.local, platform);
    (!is_root).then(|| local_path_to_host(local_path, &place.roots, platform))
}

/// `isPlainIdName(agentSessionId)`: whether an id can be a file's name.
#[must_use]
pub fn is_plain_id_name(agent_session_id: &str) -> bool {
    let is_word = |character: char| character.is_ascii_alphanumeric() || character == '_';
    agent_session_id.starts_with(is_word)
        && agent_session_id
            .chars()
            .all(|character| is_word(character) || matches!(character, '.' | '-'))
}

/// `localSegments(hostRest)`, joined to a folder. A backslash in a name is no separator on the host, so it
/// must not become one here.
fn join_host_rest(folder: &str, host_rest: &str, platform: Platform) -> String {
    let host_rest = if platform.is_windows() {
        host_rest.replace('\\', "_")
    } else {
        host_rest.to_owned()
    };
    let segments = host_rest.split('/').filter(|segment| !segment.is_empty());
    let parts: Vec<&str> = std::iter::once(folder).chain(segments).collect();
    platform.join(&parts)
}

/// `hostPathToLocal(hostPath, roots)`. A path in no root stays as it is.
#[must_use]
pub fn host_path_to_local(host_path: &str, roots: &[SshRoot], platform: Platform) -> String {
    let Some(best) = longest_host_root(roots, host_path) else {
        return host_path.to_owned();
    };
    let normalized = normalized_host(host_path);
    let rest = after_length_of(&normalized, &normalized_host(&best.host));
    join_host_rest(&best.local, rest, platform)
}

/// `mirrorPathToHost(localPath, place)`: a path in the folder that stands in for the host's home.
#[must_use]
pub fn mirror_path_to_host(
    local_path: &str,
    place: &SshCliPlace,
    platform: Platform,
) -> Option<String> {
    if place.local_home.is_empty() {
        return None;
    }
    let relative = platform.relative(&place.local_home, local_path);
    let separator = platform.separator();
    let is_outside = relative
        .strip_prefix("..")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(separator));
    if relative.is_empty() || is_outside || platform.is_absolute(&relative) {
        return None;
    }
    let relative = relative.replace(separator, "/");
    Some(format!("{}/{relative}", normalized_host(&place.home)))
}

/// `remoteExportPath(place, agentName, agentSessionId)`
#[must_use]
pub fn remote_export_path(
    place: Option<&CliPlace>,
    agent_name: &str,
    agent_session_id: Option<&str>,
    platform: Platform,
) -> Option<String> {
    let Some(CliPlace::Ssh(place)) = place else {
        return None;
    };
    let id = agent_session_id.filter(|id| is_plain_id_name(id))?;
    let file = format!("{id}.json");
    Some(platform.join(&[
        &place.local_home,
        ".kangentic",
        "transcripts",
        agent_name,
        &file,
    ]))
}

/// `hostPathToMirror(hostPath, place)`
#[must_use]
pub fn host_path_to_mirror(
    host_path: &str,
    place: &SshCliPlace,
    platform: Platform,
) -> Option<String> {
    if place.local_home.is_empty() || !host_path.starts_with('/') {
        return None;
    }
    let normalized = normalized_host(host_path);
    let rest = normalized
        .strip_prefix(&normalized_host(&place.home))?
        .strip_prefix('/')?;
    Some(join_host_rest(&place.local_home, rest, platform))
}

/// `isUsableDistroName(name)`: whether the session's shell line can name it.
fn is_usable_distro_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(is_space) && !name.starts_with('-')
}

/// A CLI's path that leads into a distro.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WslCliPath {
    pub distro: String,
    pub linux_cli_path: String,
}

/// `parseWslCliPath(cliPath, platform)`
#[must_use]
pub fn parse_wsl_cli_path(cli_path: Option<&str>, platform: Platform) -> Option<WslCliPath> {
    let cli_path = cli_path.filter(|_| platform.is_windows())?;
    let parsed = parse_wsl_unc_path(cli_path)?;
    (parsed.linux_path != "/" && is_usable_distro_name(&parsed.distro)).then_some(WslCliPath {
        distro: parsed.distro,
        linux_cli_path: parsed.linux_path,
    })
}

fn is_linux_path(path: &str) -> bool {
    path.starts_with('/')
}

/// `storedEnvironment(value)`: only [`WSL_ENV_KEYS`], in their order.
fn stored_environment<'a>(value: impl Fn(&str) -> Option<&'a str>) -> IndexMap<String, String> {
    WSL_ENV_KEYS
        .iter()
        .filter_map(|key| Some((*key, value(key).filter(|value| !value.is_empty())?)))
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
}

fn kept_environment(environment: &IndexMap<String, String>) -> IndexMap<String, String> {
    stored_environment(|key| environment.get(key).map(String::as_str))
}

/// `toStoredCliTarget(place)`
#[must_use]
pub fn to_stored_cli_target(place: &CliPlace) -> StoredCliTarget {
    match place {
        CliPlace::Ssh(place) => StoredCliTarget::StoredSshCliTarget(StoredSshCliTarget {
            kind: StoredSshCliTargetKind::Ssh,
            host_id: place.host_id.clone(),
            home: place.home.clone(),
            shell_name: place.shell_name.clone(),
            local_home: place.local_home.clone(),
            roots: place.roots.clone(),
            linux_cli_path: place.linux_cli_path.clone().filter(|path| !path.is_empty()),
        }),
        CliPlace::Wsl(place) => StoredCliTarget::StoredWslCliTarget(StoredWslCliTarget {
            kind: StoredWslCliTargetKind::Wsl,
            distro: place.distro.clone(),
            home_linux: Some(place.facts.home_linux.clone()),
            home_unc: Some(place.facts.home_unc.clone()),
            unc_root: Some(place.facts.unc_root.clone()),
            env: Some(kept_environment(&place.facts.env)),
            linux_cli_path: place
                .linux_cli_path
                .clone()
                .filter(|path| is_linux_path(path)),
        }),
    }
}

/// `serializeCliTarget(place)`: the text of a session's `cli_target`.
#[must_use]
pub fn serialize_cli_target(place: Option<&CliPlace>) -> Option<String> {
    serde_json::to_string(&to_stored_cli_target(place?)).ok()
}

/// `parseStoredCliTarget(raw)`: `None` for a damaged text too, which then means this computer.
#[must_use]
pub fn parse_stored_cli_target(raw: Option<&str>) -> Option<StoredCliTarget> {
    let parsed = crate::json::parse(raw?)?;
    let text = |key: &str| {
        let value = parsed.get(key).and_then(Value::as_str);
        value.filter(|value| !value.is_empty()).map(str::to_owned)
    };
    match parsed.get("kind")?.as_str()? {
        "ssh" => {
            let root_of = |root: &Value| {
                Some(SshRoot {
                    local: root.get("local")?.as_str()?.to_owned(),
                    host: root.get("host")?.as_str()?.to_owned(),
                })
            };
            let roots = parsed.get("roots").and_then(Value::as_array);
            Some(StoredCliTarget::StoredSshCliTarget(StoredSshCliTarget {
                kind: StoredSshCliTargetKind::Ssh,
                host_id: text("hostId")?,
                home: text("home").unwrap_or_default(),
                shell_name: text("shellName").unwrap_or_else(|| "sh".to_owned()),
                local_home: text("localHome").unwrap_or_default(),
                roots: roots.into_iter().flatten().filter_map(root_of).collect(),
                linux_cli_path: text("linuxCliPath"),
            }))
        }
        "wsl" => {
            let env = parsed
                .get("env")
                .filter(|env| env.is_object() || env.is_array())
                .map(|env| stored_environment(|key| env.get(key).and_then(Value::as_str)));
            Some(StoredCliTarget::StoredWslCliTarget(StoredWslCliTarget {
                kind: StoredWslCliTargetKind::Wsl,
                distro: text("distro").filter(|distro| is_usable_distro_name(distro))?,
                home_linux: text("homeLinux"),
                home_unc: text("homeUnc"),
                unc_root: text("uncRoot"),
                env,
                linux_cli_path: text("linuxCliPath").filter(|path| is_linux_path(path)),
            }))
        }
        _ => None,
    }
}

/// `placeFromStored(stored)`: with no call into the distro or to the host.
#[must_use]
pub fn place_from_stored(stored: &StoredCliTarget) -> Option<CliPlace> {
    let given = |value: &Option<String>| value.clone().filter(|value| !value.is_empty());
    match stored {
        StoredCliTarget::StoredSshCliTarget(stored) => Some(CliPlace::Ssh(SshCliPlace {
            host_id: stored.host_id.clone(),
            home: stored.home.clone(),
            shell_name: stored.shell_name.clone(),
            local_home: stored.local_home.clone(),
            roots: stored.roots.clone(),
            linux_cli_path: given(&stored.linux_cli_path),
            files: None,
        })),
        StoredCliTarget::StoredWslCliTarget(stored) => Some(CliPlace::Wsl(WslCliPlace {
            distro: stored.distro.clone(),
            facts: WslDistroFacts {
                distro: stored.distro.clone(),
                home_linux: stored.home_linux.clone().unwrap_or_default(),
                home_unc: given(&stored.home_unc)?,
                unc_root: given(&stored.unc_root)?,
                interactive_path: String::new(),
                env: stored
                    .env
                    .as_ref()
                    .map(kept_environment)
                    .unwrap_or_default(),
                networking_mode: NetworkingMode::Unknown,
            },
            linux_cli_path: stored
                .linux_cli_path
                .clone()
                .filter(|path| is_linux_path(path)),
        })),
    }
}

/// `targetOfPlace(place)`: `None` when the place does not say where the CLI is.
#[must_use]
pub fn target_of_place(place: &CliPlace) -> Option<CliTarget> {
    let path = place.linux_cli_path().filter(|path| is_linux_path(path))?;
    Some(CliTarget::new(place.clone(), path))
}

/// `placeOfRecord(record)`, from the row's `cli_target`.
#[must_use]
pub fn place_of_record(cli_target: Option<&str>) -> Option<CliPlace> {
    place_from_stored(&parse_stored_cli_target(cli_target)?)
}

/// `isSameCliPlace(storedCliTarget, place)`
#[must_use]
pub fn is_same_cli_place(stored_cli_target: Option<&str>, place: Option<&CliPlace>) -> bool {
    let stored = parse_stored_cli_target(stored_cli_target);
    stored.as_ref().map(stored_place_identity) == place.map(place_identity)
}

/// `placeIdentity(place)`
#[must_use]
pub fn place_identity(place: &CliPlace) -> String {
    match place {
        CliPlace::Ssh(place) => format!("ssh:{}", place.host_id),
        CliPlace::Wsl(place) => format!("wsl:{}", place.distro.to_lowercase()),
    }
}

/// `placeIdentity(stored)`
#[must_use]
pub fn stored_place_identity(stored: &StoredCliTarget) -> String {
    match stored {
        StoredCliTarget::StoredSshCliTarget(stored) => format!("ssh:{}", stored.host_id),
        StoredCliTarget::StoredWslCliTarget(stored) => {
            format!("wsl:{}", stored.distro.to_lowercase())
        }
    }
}

/// `cliPathForTarget(windowsPath, place)`: a path of this computer as the CLI has to be told it.
#[must_use]
pub fn cli_path_for_target(
    windows_path: &str,
    place: Option<&CliPlace>,
    platform: Platform,
) -> String {
    match place {
        None => to_forward_slash(windows_path),
        Some(CliPlace::Ssh(place)) => {
            let mirrored = if is_under_local_root(windows_path, &place.roots, platform) {
                None
            } else {
                mirror_path_to_host(windows_path, place, platform)
            };
            mirrored.unwrap_or_else(|| local_path_to_host(windows_path, &place.roots, platform))
        }
        Some(CliPlace::Wsl(place)) => {
            let into_distro = parse_wsl_unc_path(windows_path);
            if into_distro
                .is_some_and(|inside| inside.distro.to_lowercase() != place.distro.to_lowercase())
            {
                return windows_path.to_owned();
            }
            to_wsl_path(windows_path)
        }
    }
}

/// `driveMountToWindowsPath(linuxPath)`: `/mnt/c/work` is `C:\work`.
#[must_use]
pub fn drive_mount_to_windows_path(linux_path: &str) -> Option<String> {
    static DRIVE_MOUNT: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^\/mnt\/([a-zA-Z])(?:\/(.*))?$", ""));
    let found = DRIVE_MOUNT.captures(linux_path)?;
    let drive = found.get(1)?.as_str().to_uppercase();
    let rest = found.get(2).map_or("", |rest| rest.as_str());
    Some(format!(r"{drive}:\{}", backslashed(rest)))
}

fn backslashed(linux_path: &str) -> String {
    let segments: Vec<&str> = linux_path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    segments.join("\\")
}

/// `linuxPathOnShare(linuxPath, uncRoot)`
#[must_use]
pub fn linux_path_on_share(linux_path: &str, unc_root: &str) -> String {
    let inside = backslashed(linux_path);
    if inside.is_empty() {
        unc_root.to_owned()
    } else {
        format!(r"{unc_root}\{inside}")
    }
}

/// `hostPathForTarget(cliSidePath, place)`: a path the CLI told, as this computer can open it.
#[must_use]
pub fn host_path_for_target(
    cli_side_path: &str,
    place: Option<&CliPlace>,
    platform: Platform,
) -> String {
    let Some(place) = place.filter(|_| cli_side_path.starts_with('/')) else {
        return cli_side_path.to_owned();
    };
    match place {
        CliPlace::Ssh(place) => {
            if is_under_host_root(cli_side_path, &place.roots) {
                return host_path_to_local(cli_side_path, &place.roots, platform);
            }
            host_path_to_mirror(cli_side_path, place, platform)
                .unwrap_or_else(|| cli_side_path.to_owned())
        }
        CliPlace::Wsl(place) => drive_mount_to_windows_path(cli_side_path)
            .unwrap_or_else(|| linux_path_on_share(cli_side_path, &place.facts.unc_root)),
    }
}

/// `pulledProjectRoot(options)`
#[must_use]
pub fn pulled_project_root<'a>(
    cwd: &'a str,
    project_root: Option<&'a str>,
    place: Option<&CliPlace>,
) -> &'a str {
    if place.is_some_and(CliPlace::is_ssh) {
        return cwd;
    }
    project_root.filter(|root| !root.is_empty()).unwrap_or(cwd)
}

/// `cliHomeDir(place)`. `home` is this computer's `os.homedir()`.
#[must_use]
pub fn cli_home_dir<'a>(place: Option<&'a CliPlace>, home: &'a str) -> &'a str {
    match place {
        None => home,
        Some(CliPlace::Ssh(place)) => &place.local_home,
        Some(CliPlace::Wsl(place)) => &place.facts.home_unc,
    }
}

/// `cliPlatformForTarget(place, platform)`
#[must_use]
pub const fn cli_platform_for_target(place: Option<&CliPlace>, platform: Platform) -> Platform {
    if place.is_some() {
        Platform::Linux
    } else {
        platform
    }
}

/// `shellForTarget(place)`
#[must_use]
pub fn shell_for_target(place: Option<&CliPlace>) -> Option<String> {
    Some(match place? {
        CliPlace::Ssh(place) => place.shell_name.clone(),
        CliPlace::Wsl(place) => format!("wsl -d {}", place.distro),
    })
}

/// `wslExecutablePath()`
#[must_use]
pub fn wsl_executable_path(environment: &Environment) -> String {
    let system_root =
        variable(environment, "SystemRoot", Platform::Windows).unwrap_or(r"C:\Windows");
    Platform::Windows.join(&[system_root, "System32", "wsl.exe"])
}

/// `WslShellSpec` of `src/main/pty/process-tag/task-process-tag.ts`: a shell line that starts WSL.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WslShellSpec {
    /// Missing for the default distro.
    pub distro: Option<String>,
}

/// What this crate asks of `src/main/pty/process-tag/`, which another crate owns.
pub trait WslTags: Send + Sync {
    /// `listInWslEnv(env, names, inheritedWslEnv)`: the variables, and `WSLENV` naming them.
    fn list_in_wsl_env(
        &self,
        environment: Environment,
        names: &[String],
        inherited_wsl_env: Option<&str>,
    ) -> Environment;

    /// `parseWslShellSpec(shell)`: `None` for a shell that is not WSL.
    fn parse_wsl_shell_spec(&self, shell: &str) -> Option<WslShellSpec>;

    /// `parseDefaultDistro(output)`, from what `wsl.exe -l -v` prints.
    fn parse_default_distro(&self, output: &str) -> Option<String>;
}

/// `CliInvocation`
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CliInvocation {
    pub file: String,
    pub args: Vec<String>,
    /// On top of this process's own.
    pub env: Environment,
}

/// Variables for a run. One with no value is taken away.
pub type RunVariables = IndexMap<String, Option<String>>;

/// `ExecCliForTargetOptions`
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecCliOptions {
    /// A folder of this computer.
    pub cwd: Option<String>,
    pub timeout: Duration,
    pub max_buffer: Option<usize>,
    pub env: Option<Environment>,
}

/// `HostCommandError`: a program that did not end well on a host.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct HostCommandError {
    pub message: String,
    pub stdout: String,
    pub stderr: String,
    /// `ENOENT` when the host could not start it.
    pub code: Option<String>,
    /// The code of a program that ran to its end.
    pub exit_code: Option<i64>,
    /// It ran out of time.
    pub killed: bool,
}

/// Why [`CliTargets::exec_cli_for_target`] gave no output.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CliRunError {
    /// In a distro.
    #[error(transparent)]
    Exec(#[from] ExecError),
    /// On a host.
    #[error(transparent)]
    Host(Box<HostCommandError>),
    /// The host was not reached.
    #[error(transparent)]
    Unreached(#[from] NodeError),
    #[error("This host has no connection to run a command through.")]
    NoConnection,
    #[error("Running a command on a remote host this way is not available yet.")]
    NotOnHost,
}

/// Reads the environment of this process.
pub type ReadEnvironment = Arc<dyn Fn() -> Environment + Send + Sync>;

/// Finds the place a CLI's path leads to, and runs the CLI there.
pub struct CliTargets {
    off_main: Arc<OffMain>,
    distros: Arc<WslDistros>,
    tags: Arc<dyn WslTags>,
    platform: Platform,
    environment: ReadEnvironment,
}

impl CliTargets {
    #[must_use]
    pub fn new(
        off_main: Arc<OffMain>,
        distros: Arc<WslDistros>,
        tags: Arc<dyn WslTags>,
        platform: Platform,
    ) -> Self {
        Self {
            off_main,
            distros,
            tags,
            platform,
            environment: Arc::new(process_environment),
        }
    }

    /// With an environment other than this process's own.
    #[must_use]
    pub fn with_environment(mut self, environment: ReadEnvironment) -> Self {
        self.environment = environment;
        self
    }

    /// The environment every run starts from.
    pub(in crate::agent) fn environment(&self) -> Environment {
        (self.environment)()
    }

    /// The path, when the adapter runs from WSL and the path leads into a distro.
    fn wsl_path(&self, cli_path: Option<&str>, adapter_supports_wsl: bool) -> Option<WslCliPath> {
        parse_wsl_cli_path(cli_path.filter(|_| adapter_supports_wsl), self.platform)
    }

    /// `resolveCliTarget(cliPath, adapterSupportsWsl)`: `None` for a CLI of this computer.
    pub async fn resolve_cli_target(
        &self,
        cli_path: Option<&str>,
        adapter_supports_wsl: bool,
    ) -> Result<Option<CliTarget>, WslFactsError> {
        let Some(path) = self.wsl_path(cli_path, adapter_supports_wsl) else {
            return Ok(None);
        };
        let facts = self.distros.resolve_facts(&path.distro).await?;
        Ok(Some(wsl_target(path, facts)))
    }

    /// `peekCliTarget(cliPath, adapterSupportsWsl)`: only from a distro that was read already.
    #[must_use]
    pub fn peek_cli_target(
        &self,
        cli_path: Option<&str>,
        adapter_supports_wsl: bool,
    ) -> Option<CliTarget> {
        let path = self.wsl_path(cli_path, adapter_supports_wsl)?;
        let facts = self.distros.peek_facts(&path.distro)?;
        Some(wsl_target(path, facts))
    }

    /// `mayReadPlaceUnattended(place)`: whether a read starts nothing. One in a distro that is stopped would
    /// start it.
    pub async fn may_read_place_unattended(&self, place: Option<&CliPlace>) -> bool {
        match place {
            Some(CliPlace::Wsl(place)) => self.distros.is_running(&place.distro).await,
            _ => true,
        }
    }

    /// `cliInvocationForTarget(target, cliArgs, env)`
    pub fn cli_invocation_for_target(
        &self,
        target: &CliTarget,
        cli_args: &[String],
        env: &RunVariables,
    ) -> Result<CliInvocation, CliRunError> {
        let CliPlace::Wsl(place) = target.place() else {
            return Err(CliRunError::NotOnHost);
        };
        let environment = (self.environment)();
        let mut args = ["-d", place.distro.as_str(), "-e", "env"]
            .map(str::to_owned)
            .to_vec();
        let mut assigned = Environment::new();
        for (name, value) in env {
            match value {
                Some(value) => {
                    assigned.insert(name.clone(), value.clone());
                }
                None => args.extend(["-u".to_owned(), name.clone()]),
            }
        }
        if !place.facts.interactive_path.is_empty() {
            args.push(format!("PATH={}", place.facts.interactive_path));
        }
        args.push(target.linux_cli_path().to_owned());
        args.extend_from_slice(cli_args);
        let names: Vec<String> = assigned.keys().cloned().collect();
        if !names.is_empty() {
            let inherited = variable(&environment, "WSLENV", self.platform);
            assigned = self.tags.list_in_wsl_env(assigned, &names, inherited);
        }
        Ok(CliInvocation {
            file: wsl_executable_path(&environment),
            args,
            env: assigned,
        })
    }

    /// `execCliForTarget(target, cliArgs, options)`
    pub async fn exec_cli_for_target(
        &self,
        target: &CliTarget,
        cli_args: &[String],
        options: ExecCliOptions,
    ) -> Result<ExecOutput, CliRunError> {
        if let CliPlace::Ssh(place) = target.place() {
            return self
                .exec_cli_on_host(target, place, cli_args, options)
                .await;
        }
        let variables = options.env.unwrap_or_default();
        let variables = variables
            .into_iter()
            .map(|(name, value)| (name, Some(value)));
        let invocation = self.cli_invocation_for_target(target, cli_args, &variables.collect())?;
        let own = invocation.env.iter();
        let own = own.map(|(name, value)| (name.as_str(), Some(value.as_str())));
        let overrides = std::iter::once(("WSL_UTF8", Some("1"))).chain(own);
        let options = ExecOptions {
            env: Some(child_process_env_over(&(self.environment)(), overrides)),
            timeout: Some(options.timeout),
            windows_hide: true,
            cwd: options.cwd.filter(|cwd| !cwd.is_empty()),
            max_buffer: options.max_buffer.filter(|bytes| *bytes > 0),
        };
        let run = self
            .off_main
            .exec_file_async(&invocation.file, &invocation.args, options);
        Ok(run.await?)
    }

    /// `execCliOnHost(target, cliArgs, options)`
    async fn exec_cli_on_host(
        &self,
        target: &CliTarget,
        place: &SshCliPlace,
        cli_args: &[String],
        options: ExecCliOptions,
    ) -> Result<ExecOutput, CliRunError> {
        let files = place.files.as_ref().ok_or(CliRunError::NoConnection)?;
        let program = target.linux_cli_path();
        let cwd = options.cwd.filter(|cwd| !cwd.is_empty());
        let request = HostCommandRequest {
            file: program.to_owned(),
            args: cli_args.to_vec(),
            cwd: cwd.map(|cwd| cli_path_for_target(&cwd, Some(target.place()), self.platform)),
            env: options.env,
            timeout_ms: u64::try_from(options.timeout.as_millis()).unwrap_or(u64::MAX),
            ..HostCommandRequest::default()
        };
        let result = files.run_command(request).await?;
        let failed = |message: String, code: Option<&str>, exit_code: Option<i64>, killed: bool| {
            Err(CliRunError::Host(Box::new(HostCommandError {
                message,
                stdout: result.stdout.clone(),
                stderr: result.stderr.clone(),
                code: code.map(str::to_owned),
                exit_code,
                killed,
            })))
        };
        if let Some(error) = result.error.as_ref().filter(|error| !error.is_empty()) {
            let code = files.is_command_not_started(error).then_some("ENOENT");
            return failed(error.clone(), code, None, false);
        }
        if result.timed_out {
            // `Math.round`: a half goes up.
            let seconds = (options.timeout.as_millis() + 500) / 1000;
            let message = format!("{program} did not finish in {seconds} s on the host.");
            return failed(message, None, None, true);
        }
        if result.code != Some(0) {
            let code = result
                .code
                .map_or_else(|| "null".to_owned(), |code| code.to_string());
            let message = format!("{program} exited with code {code} on the host.");
            return failed(message, None, result.code, false);
        }
        Ok(ExecOutput {
            stdout: result.stdout,
            stderr: result.stderr,
        })
    }
}

fn wsl_target(path: WslCliPath, facts: WslDistroFacts) -> CliTarget {
    let place = CliPlace::Wsl(WslCliPlace {
        distro: path.distro,
        facts,
        linux_cli_path: None,
    });
    CliTarget::new(place, path.linux_cli_path)
}

#[cfg(test)]
mod tests;
