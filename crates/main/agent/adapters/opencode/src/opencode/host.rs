//! The version of the OpenCode on each remote host, which only the host can say.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, CliTargets, ExecCliOptions, SshCliPlace,
};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js::first_units;

use crate::js;

const PROGRAM: &str = "opencode";
const VERSION_TIMEOUT: Duration = Duration::from_secs(15);
const VERSION_MAX_BUFFER: usize = 64 * 1024;
const LONGEST_LINE: usize = 160;

/// `firstLineOf(text)`: the first line that says something, cut when it is long.
pub(super) fn first_line_of(text: &str) -> String {
    let line = text.split('\n').map(js::trim).find(|line| !line.is_empty());
    let line = line.unwrap_or_default();
    if js::length(line) > LONGEST_LINE {
        format!("{}...", first_units(line, LONGEST_LINE - 3))
    } else {
        line.to_owned()
    }
}

#[derive(Debug, Clone, Default)]
struct Probed {
    version: Option<String>,
    /// What went wrong the last time it was asked.
    failure: Option<String>,
}

/// `hostVersions` and `hostVersionFailures`, by the host and the CLI's path there.
pub(super) struct HostVersions {
    targets: Arc<CliTargets>,
    probed: Mutex<HashMap<(String, String), Probed>>,
}

/// `hostVersionKey(place)`
fn key(place: &SshCliPlace) -> (String, String) {
    let program = place.linux_cli_path.as_deref().unwrap_or(PROGRAM);
    (place.host_id.clone(), program.to_owned())
}

impl HostVersions {
    pub fn new(targets: Arc<CliTargets>) -> Self {
        Self {
            targets,
            probed: Mutex::default(),
        }
    }

    fn probed(&self) -> MutexGuard<'_, HashMap<(String, String), Probed>> {
        self.probed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn version(&self, place: &SshCliPlace) -> Option<String> {
        self.probed().get(&key(place))?.version.clone()
    }

    pub fn failure(&self, place: &SshCliPlace) -> Option<String> {
        self.probed().get(&key(place))?.failure.clone()
    }

    pub fn forget(&self) {
        self.probed().clear();
    }

    /// `probeHostVersion(place)`: asks the host until it has answered once.
    pub async fn probe(&self, place: &SshCliPlace) {
        if self.version(place).is_some() {
            return;
        }
        let answer = self.ask(place).await;
        let mut probed = self.probed();
        let known = probed.entry(key(place)).or_default();
        match answer {
            Ok(version) => {
                *known = Probed {
                    version: Some(version),
                    failure: None,
                }
            }
            Err(failure) => known.failure = Some(failure),
        }
    }

    async fn ask(&self, place: &SshCliPlace) -> Result<String, String> {
        static VERSION: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\d+\.\d+", ""));
        let (_, program) = key(place);
        let target = CliTarget::new(CliPlace::Ssh(place.clone()), program);
        let options = ExecCliOptions {
            timeout: VERSION_TIMEOUT,
            max_buffer: Some(VERSION_MAX_BUFFER),
            ..ExecCliOptions::default()
        };
        let args = ["--version".to_owned()];
        let run = self
            .targets
            .exec_cli_for_target(&target, &args, options)
            .await;
        let output = run.map_err(|error| {
            let line = first_line_of(&error.to_string());
            tracing::warn!("[opencode] Could not read the host's OpenCode version: {line}");
            format!("opencode --version on the host failed: {line}")
        })?;
        let mut lines = output.stdout.split('\n').map(js::trim);
        lines
            .find(|line| VERSION.is_match(line))
            .map(str::to_owned)
            .ok_or_else(|| "opencode --version on the host printed no version.".to_owned())
    }
}
