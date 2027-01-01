//! `config-toml.ts`: Codex's own folder, and the `[projects.'<path>']` tables of its `config.toml`.
//!
//! The file is the user's, so it is read and changed line by line. That keeps their comments and their order.
//! Codex writes one path in several ways: in single or double quotes, with either slash, and with `\\?\` in front.

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, host_path_for_target};
use kangentic_agent_common::shared::child_env::variable;
use kangentic_agent_launch::folders::SerialLock;
use kangentic_shared_domain::js;

use crate::Machine;
use crate::shared::{js_regex, share};

const LONG_PATH_PREFIX: &str = r"\\?\";

/// `codexHomeDir(place)`: `$CODEX_HOME`, or `~/.codex`, of the computer the CLI runs on.
#[must_use]
pub fn codex_home_dir(machine: &Machine, place: Option<&CliPlace>) -> String {
    let platform = machine.platform;
    let is_given = |folder: &&str| !js::trim(folder).is_empty();
    match place {
        // The copy of the host's home on this computer, never this user's own folder.
        Some(CliPlace::Ssh(host)) => platform.join(&[&host.local_home, ".codex"]),
        Some(CliPlace::Wsl(distro)) => {
            let folder = distro.facts.env.get("CODEX_HOME").map(String::as_str);
            folder.filter(is_given).map_or_else(
                || platform.join(&[&distro.facts.home_unc, ".codex"]),
                |folder| host_path_for_target(js::trim(folder), place, platform),
            )
        }
        None => {
            let environment = (machine.environment)();
            variable(&environment, "CODEX_HOME", platform)
                .filter(is_given)
                .map_or_else(
                    || platform.join(&[&machine.home, ".codex"]),
                    |folder| platform.resolve(&[folder]),
                )
        }
    }
}

/// `configTomlPath(place)`
#[must_use]
pub fn config_toml_path(machine: &Machine, place: Option<&CliPlace>) -> String {
    machine
        .platform
        .join(&[&codex_home_dir(machine, place), "config.toml"])
}

/// The `config.toml` as this app changes it, one change at a time: `withCodexConfigLock`. The app makes one.
#[derive(Debug, Clone)]
pub struct CodexConfig {
    machine: Machine,
    turn: Arc<SerialLock>,
}

impl CodexConfig {
    #[must_use]
    pub fn new(machine: Machine) -> Self {
        let turn = Arc::default();
        Self { machine, turn }
    }

    pub(super) const fn machine(&self) -> &Machine {
        &self.machine
    }

    /// Does the change after all that came before it. It goes on when nobody waits for it.
    pub(super) async fn change<Answer: Clone + Send + Sync + 'static>(
        &self,
        work: impl FnOnce(&Machine) -> Answer + Send + 'static,
    ) -> Answer {
        let Self { machine, turn } = self.clone();
        share(async move { turn.run(machine.blocking(work)).await }).await
    }
}

/// A `[projects.'<path>']` line in its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedHeader {
    pub prefix: String,
    pub suffix: String,
    pub quote: char,
    pub inner_path: String,
    pub had_long_path_prefix: bool,
}

/// `parseHeaderLine(line)`
#[must_use]
pub fn parse_header_line(line: &str) -> Option<ParsedHeader> {
    let header = js_regex!(r#"^(\s*\[projects\.)('([^']*)'|"((?:[^"\\]|\\.)*)")(\]\s*\r?)$"#);
    let parts = header.captures(line)?;
    let text = |group: usize| parts.get(group).map(|part| part.as_str());
    let (quote, inner_path) = match text(3) {
        Some(literal) => ('\'', literal.to_owned()),
        None => ('"', text(4)?.replace("\\\"", "\"").replace(r"\\", r"\")),
    };
    Some(ParsedHeader {
        prefix: text(1)?.to_owned(),
        suffix: text(5)?.to_owned(),
        quote,
        had_long_path_prefix: inner_path.starts_with(LONG_PATH_PREFIX),
        inner_path,
    })
}

/// `stripLongPathPrefix(rawPath)`
#[must_use]
pub fn strip_long_path_prefix(raw_path: &str) -> &str {
    raw_path.strip_prefix(LONG_PATH_PREFIX).unwrap_or(raw_path)
}

/// `applyLongPathPrefix(nativePath, hadPrefix)`
#[must_use]
pub fn apply_long_path_prefix(native_path: &str, had_prefix: bool) -> String {
    let prefix = if had_prefix { LONG_PATH_PREFIX } else { "" };
    format!("{prefix}{native_path}")
}

/// Whose paths a `config.toml` holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigPaths {
    /// This computer's.
    Local(Platform),
    /// A Linux host's, whatever this computer is.
    Host,
}

/// `normalizeForCompare(raw, hostPaths)`: one spelling for all that name the same folder.
#[must_use]
pub fn normalize_for_compare(raw: &str, paths: ConfigPaths) -> String {
    let stripped = strip_long_path_prefix(raw);
    match paths {
        ConfigPaths::Host => {
            let normalized = Platform::Linux.normalize(&stripped.replace('\\', "/"));
            normalized.trim_end_matches('/').to_owned()
        }
        ConfigPaths::Local(platform) => {
            let normalized = platform.normalize(stripped);
            let folder = normalized.trim_end_matches(['\\', '/']);
            if platform.is_windows() {
                folder.to_lowercase()
            } else {
                folder.to_owned()
            }
        }
    }
}

/// `readTrustLevel(configLines, targetPath, hostPaths)`: what Codex has written down for the folder.
#[must_use]
pub fn read_trust_level<'line>(
    config_lines: impl IntoIterator<Item = &'line str>,
    target_path: &str,
    paths: ConfigPaths,
) -> Option<&'line str> {
    let target = normalize_for_compare(target_path, paths);
    let mut inside_target = false;
    for line in config_lines {
        if let Some(header) = parse_header_line(line) {
            inside_target = normalize_for_compare(&header.inner_path, paths) == target;
        } else if inside_target {
            if js_regex!(r"^\s*\[").is_match(line) {
                inside_target = false;
                continue;
            }
            let level = js_regex!(r#"^\s*trust_level\s*=\s*(?:'([^']*)'|"((?:[^"\\]|\\.)*)")"#);
            if let Some(found) = level.captures(line) {
                return found
                    .get(1)
                    .or_else(|| found.get(2))
                    .map(|level| level.as_str());
            }
        }
    }
    None
}
