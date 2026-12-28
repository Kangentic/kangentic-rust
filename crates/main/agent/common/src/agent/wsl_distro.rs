//! `wsl-distro.ts`: what the app has to know of a WSL distro to run a CLI in it.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use super::lines_of;
use crate::clock::Clock;
use crate::js_regex::JsRegex;
use crate::shared::child_env::child_process_env;
use crate::text_enum::text_enum;
use crate::utility_process::off_main_cli::OffMain;
use crate::utility_process::off_main_exec::{ExecError, ExecOptions, ExecOutput};
use crate::{SharedAnswer, lock, share};
use kangentic_shared_domain::js::trim;

text_enum! {
    /// How a distro reaches the network.
    pub enum NetworkingMode {
        Nat = "nat",
        Mirrored = "mirrored",
        Unknown = "unknown",
    }
}

/// `WslDistroFacts`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WslDistroFacts {
    pub distro: String,
    /// The user's home as the distro names it.
    pub home_linux: String,
    /// The same folder as Windows names it.
    pub home_unc: String,
    /// The distro's root as Windows names it, with no slash at the end.
    pub unc_root: String,
    /// The `PATH` of an interactive shell, where a version manager puts its programs.
    pub interactive_path: String,
    /// The agents' own home folders the shell sets, by [`WSL_ENV_KEYS`].
    pub env: IndexMap<String, String>,
    pub networking_mode: NetworkingMode,
}

/// The variables that move an agent's home. Nothing else of the shell's is kept.
pub const WSL_ENV_KEYS: [&str; 10] = [
    "CODEX_HOME",
    "GEMINI_CLI_HOME",
    "GROK_HOME",
    "COPILOT_HOME",
    "KIMI_CODE_HOME",
    "QWEN_HOME",
    "QWEN_RUNTIME_DIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
];

/// `WslExec`: runs `wsl.exe` with these arguments, for at most this long.
pub type WslExec = Arc<
    dyn Fn(Vec<String>, Duration) -> BoxFuture<'static, Result<ExecOutput, ExecError>>
        + Send
        + Sync,
>;

const WSL_FACTS_TIMEOUT: Duration = Duration::from_secs(30);
const ENV_BEGIN_MARKER: &str = "__KANGENTIC_ENV_BEGIN__";
const ENV_END_MARKER: &str = "__KANGENTIC_ENV_END__";
const INTERACTIVE_ENV_SCRIPT: &str = r#"exec "${SHELL:-/bin/sh}" -ic 'printf "%s\n" __KANGENTIC_ENV_BEGIN__; env; printf "%s\n" __KANGENTIC_ENV_END__' </dev/null"#;
const PATHS_AND_MODE_SCRIPT: &str =
    r#"wslpath -w "$1"; wslpath -w /; wslinfo --networking-mode 2>/dev/null || echo unknown"#;

/// `cleanWslText(text)`: an older `wsl.exe` prints UTF-16, whose NULs are left in the text.
fn clean_wsl_text(text: &str) -> String {
    text.replace('\0', "")
}

/// The lines that hold something, trimmed.
fn full_lines_of(text: &str) -> impl Iterator<Item = &str> {
    lines_of(text).map(trim).filter(|line| !line.is_empty())
}

/// `defaultWslExec(args, timeoutMs)`
#[must_use]
pub fn default_wsl_exec(off_main: Arc<OffMain>) -> WslExec {
    Arc::new(move |args, timeout| {
        let off_main = Arc::clone(&off_main);
        Box::pin(async move {
            let options = ExecOptions {
                env: Some(child_process_env([("WSL_UTF8", Some("1"))])),
                timeout: Some(timeout),
                windows_hide: true,
                max_buffer: Some(4 * 1024 * 1024),
                ..ExecOptions::default()
            };
            off_main.exec_file_async("wsl.exe", &args, options).await
        })
    })
}

/// `parseInteractiveEnvironment(stdout)`: `PATH`, `HOME` and the agents' homes, from between the markers.
#[must_use]
pub fn parse_interactive_environment(stdout: &str) -> IndexMap<String, String> {
    let text = clean_wsl_text(stdout);
    let lines: Vec<&str> = lines_of(&text).collect();
    let mut captured = IndexMap::new();
    let Some(begin) = lines.iter().position(|line| *line == ENV_BEGIN_MARKER) else {
        return captured;
    };
    let inside = &lines[begin + 1..];
    let Some(end) = inside.iter().position(|line| *line == ENV_END_MARKER) else {
        return captured;
    };
    for line in &inside[..end] {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if matches!(key, "PATH" | "HOME") || WSL_ENV_KEYS.contains(&key) {
            captured.insert(key.to_owned(), value.to_owned());
        }
    }
    captured
}

/// What the second script prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathsAndMode {
    pub home_unc: String,
    pub unc_root: String,
    pub networking_mode: NetworkingMode,
}

/// `parsePathsAndMode(stdout)`
#[must_use]
pub fn parse_paths_and_mode(stdout: &str) -> Option<PathsAndMode> {
    static LAST_SLASHES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"[\\/]+$", ""));
    let text = clean_wsl_text(stdout);
    let mut lines = full_lines_of(&text);
    let (home_unc, root) = (lines.next()?, lines.next()?);
    Some(PathsAndMode {
        home_unc: home_unc.to_owned(),
        unc_root: LAST_SLASHES.replace(root, ""),
        networking_mode: match lines.next() {
            Some("nat") => NetworkingMode::Nat,
            Some("mirrored") => NetworkingMode::Mirrored,
            _ => NetworkingMode::Unknown,
        },
    })
}

/// `describeWslFailure(error)`: the first line the run printed, or else the first of its message.
#[must_use]
pub fn describe_wsl_failure(error: &ExecError) -> String {
    let first_line = |text: &str| {
        full_lines_of(&clean_wsl_text(text))
            .next()
            .map(str::to_owned)
    };
    let printed = match error {
        ExecError::Failed(failure) => {
            first_line(&failure.stderr).or_else(|| first_line(&failure.stdout))
        }
        _ => None,
    };
    printed.unwrap_or_else(|| {
        let message = clean_wsl_text(&error.to_string());
        lines_of(&message).next().unwrap_or_default().to_owned()
    })
}

/// Why a distro could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WslFactsError {
    /// What `wsl.exe` said.
    #[error("{0}")]
    Wsl(String),
    #[error("Could not read HOME and PATH from an interactive shell in {0}.")]
    NoHomeOrPath(String),
    #[error("wslpath gave no Windows path for {0}.")]
    NoWindowsPath(String),
}

/// `readDistroFacts(distro, run)`
async fn read_distro_facts(distro: String, run: WslExec) -> Result<WslDistroFacts, WslFactsError> {
    let run_script = async |script: &str, more: &[&str]| {
        let args = ["-d", distro.as_str(), "-e", "sh", "-c", script];
        let args = args
            .iter()
            .chain(more)
            .map(|arg| (*arg).to_owned())
            .collect();
        let output = run(args, WSL_FACTS_TIMEOUT).await;
        output.map_err(|error| WslFactsError::Wsl(describe_wsl_failure(&error)))
    };
    let capture = run_script(INTERACTIVE_ENV_SCRIPT, &[]).await?;
    let environment = parse_interactive_environment(&capture.stdout);
    let value = |key: &str| environment.get(key).filter(|value| !value.is_empty());
    let (Some(home_linux), Some(interactive_path)) = (value("HOME"), value("PATH")) else {
        return Err(WslFactsError::NoHomeOrPath(distro.clone()));
    };
    let output = run_script(PATHS_AND_MODE_SCRIPT, &["sh", home_linux]).await?;
    let Some(paths) = parse_paths_and_mode(&output.stdout) else {
        return Err(WslFactsError::NoWindowsPath(distro.clone()));
    };
    let env = WSL_ENV_KEYS
        .iter()
        .filter_map(|key| Some(((*key).to_owned(), value(key)?.clone())));
    Ok(WslDistroFacts {
        home_linux: home_linux.clone(),
        interactive_path: interactive_path.clone(),
        env: env.collect(),
        home_unc: paths.home_unc,
        unc_root: paths.unc_root,
        networking_mode: paths.networking_mode,
        distro: distro.clone(),
    })
}

/// `parseRunningDistroNames(stdout)`: the names in small letters.
#[must_use]
pub fn parse_running_distro_names(stdout: &str) -> HashSet<String> {
    full_lines_of(&clean_wsl_text(stdout))
        .map(str::to_lowercase)
        .collect()
}

const RUNNING_LIST_TTL_MS: i64 = 5_000;
const RUNNING_LIST_TIMEOUT: Duration = Duration::from_secs(10);

/// A distro being read, or read.
pub type FactsRead = SharedAnswer<Result<WslDistroFacts, WslFactsError>>;

#[derive(Default)]
struct State {
    reads: HashMap<String, (u64, FactsRead)>,
    settled: HashMap<String, WslDistroFacts>,
    read_count: u64,
    running: Option<(i64, SharedAnswer<Arc<HashSet<String>>>)>,
}

/// The distros of this computer. Each is read once, until [`WslDistros::invalidate`].
pub struct WslDistros {
    run: WslExec,
    clock: Arc<dyn Clock>,
    state: Arc<Mutex<State>>,
}

impl WslDistros {
    #[must_use]
    pub fn new(run: WslExec, clock: Arc<dyn Clock>) -> Self {
        Self {
            run,
            clock,
            state: Arc::default(),
        }
    }

    /// `resolveWslDistroFacts(distro)`. A failure is not kept. Has to be called inside a tokio runtime.
    pub fn resolve_facts(&self, distro: &str) -> FactsRead {
        let mut state = lock(&self.state);
        if let Some((_, read)) = state.reads.get(distro) {
            return read.clone();
        }
        state.read_count += 1;
        let this_read = state.read_count;
        let (run, name, shared) = (
            Arc::clone(&self.run),
            distro.to_owned(),
            Arc::clone(&self.state),
        );
        let read = share(async move {
            let result = read_distro_facts(name.clone(), run).await;
            let mut state = lock(&shared);
            if state
                .reads
                .get(&name)
                .is_some_and(|(id, _)| *id == this_read)
            {
                match &result {
                    Ok(facts) => {
                        state.settled.insert(name, facts.clone());
                    }
                    Err(_) => {
                        state.reads.remove(&name);
                    }
                }
            }
            result
        });
        state
            .reads
            .insert(distro.to_owned(), (this_read, read.clone()));
        read
    }

    /// `peekWslDistroFacts(distro)`: what a read that ended has found.
    #[must_use]
    pub fn peek_facts(&self, distro: &str) -> Option<WslDistroFacts> {
        lock(&self.state).settled.get(distro).cloned()
    }

    /// `isWslDistroRunning(distro)`. Asking starts no distro. A list that cannot be read is an empty one.
    pub async fn is_running(&self, distro: &str) -> bool {
        let now = self.clock.now_ms();
        let names = {
            let mut state = lock(&self.state);
            match &state.running {
                Some((read_at, names)) if now - read_at < RUNNING_LIST_TTL_MS => names.clone(),
                _ => {
                    let args = ["-l", "--running", "-q"].map(str::to_owned).to_vec();
                    let output = (self.run)(args, RUNNING_LIST_TIMEOUT);
                    let names = share(output.map(|output| {
                        let names = output.map(|output| parse_running_distro_names(&output.stdout));
                        Arc::new(names.unwrap_or_default())
                    }));
                    state.running = Some((now, names.clone()));
                    names
                }
            }
        };
        names.await.contains(&distro.to_lowercase())
    }

    /// `invalidateWslDistroFacts()`
    pub fn invalidate(&self) {
        let mut state = lock(&self.state);
        state.reads.clear();
        state.settled.clear();
    }
}

#[cfg(test)]
mod tests;
