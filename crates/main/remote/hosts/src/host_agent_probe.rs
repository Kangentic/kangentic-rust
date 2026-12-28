//! `src/main/remote/host-agent-probe.ts`: whether an agent's CLI is on a host.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use kangentic_agent_common::SharedAnswer;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{
    HostCommandRequest, HostCommandResult, is_host_command_not_started,
};
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::Number;
use serde::Serialize;

use crate::error::Result;
use crate::{lock, share};

/// "Unknown" is never "missing": the host did not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HostAgentStatus {
    Found,
    Missing,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HostAgentProbe {
    pub status: HostAgentStatus,
    pub version: Option<String>,
    /// Why it is unknown.
    pub detail: Option<String>,
}

/// Runs a command on the host with this id.
pub type HostCommandRunner =
    Arc<dyn Fn(&str, HostCommandRequest) -> Later<Result<HostCommandResult>> + Send + Sync>;

const SHELL_COMMAND_NOT_FOUND: i64 = 127;
const PROBE_TIMEOUT_MS: f64 = 10_000.0;

#[must_use]
pub fn version_from_output(output: &str) -> Option<String> {
    static VERSION: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"\d+\.\d+(?:\.\d+)?(?:[-+.][0-9A-Za-z.-]+)?", ""));
    VERSION.group(output, 0).map(str::to_owned)
}

pub async fn probe_agent_on_host(
    run_command: &HostCommandRunner,
    host_id: &str,
    cli_name: &str,
) -> HostAgentProbe {
    let unknown = |detail: String| HostAgentProbe {
        status: HostAgentStatus::Unknown,
        version: None,
        detail: Some(detail),
    };
    let missing = HostAgentProbe {
        status: HostAgentStatus::Missing,
        version: None,
        detail: None,
    };
    let request = HostCommandRequest {
        file: cli_name.to_owned(),
        args: vec!["--version".to_owned()],
        cwd: None,
        env: None,
        stdin: None,
        stdin_close_after_reply_id: None,
        timeout_ms: Number::new(PROBE_TIMEOUT_MS),
    };
    let result = match run_command(host_id, request).await {
        Ok(result) => result,
        Err(error) => return unknown(error.to_string()),
    };
    if let Some(error) = result.error.filter(|error| !error.is_empty()) {
        return if is_host_command_not_started(&error) {
            missing
        } else {
            unknown(error)
        };
    }
    if result.timed_out {
        return unknown(format!("{cli_name} --version did not answer in time"));
    }
    match result.code {
        Some(SHELL_COMMAND_NOT_FOUND) => missing,
        Some(0) => HostAgentProbe {
            status: HostAgentStatus::Found,
            version: version_from_output(&format!("{}\n{}", result.stdout, result.stderr)),
            detail: None,
        },
        code => {
            let printed = if result.stderr.is_empty() {
                &result.stdout
            } else {
                &result.stderr
            };
            let words = trim(printed).split('\n').next().unwrap_or_default();
            if words.is_empty() {
                let code = code.map_or_else(|| "null".to_owned(), |code| code.to_string());
                unknown(format!("{cli_name} --version exited with {code}"))
            } else {
                unknown(words.to_owned())
            }
        }
    }
}

type Probes = Arc<Mutex<HashMap<String, SharedAnswer<HostAgentProbe>>>>;

/// Asks a host once for each CLI, and again only while the answer is not "found".
pub struct SpawnAgentProbe {
    run_command: HostCommandRunner,
    by_host: Mutex<HashMap<String, Probes>>,
}

impl SpawnAgentProbe {
    #[must_use]
    pub fn new(run_command: HostCommandRunner) -> Self {
        Self {
            run_command,
            by_host: Mutex::default(),
        }
    }

    pub fn probe(&self, host_id: &str, cli_name: &str) -> SharedAnswer<HostAgentProbe> {
        let probes = lock(&self.by_host)
            .entry(host_id.to_owned())
            .or_default()
            .clone();
        let mut known = lock(&probes);
        if let Some(asked) = known.get(cli_name) {
            return asked.clone();
        }
        let run_command = self.run_command.clone();
        let (host_id, cli) = (host_id.to_owned(), cli_name.to_owned());
        let answers = probes.clone();
        let asked = share(async move {
            let answer = probe_agent_on_host(&run_command, &host_id, &cli).await;
            if answer.status != HostAgentStatus::Found {
                lock(&answers).remove(&cli);
            }
            answer
        });
        known.insert(cli_name.to_owned(), asked.clone());
        asked
    }

    /// Ask again from now on, because its program or its connection is new.
    pub fn forget_host(&self, host_id: &str) {
        lock(&self.by_host).remove(host_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde::Deserialize;
    use serde_json::json;

    use crate::testing::{Reply, settle};

    #[test]
    fn reads_the_version_out_of_what_a_cli_prints() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "version-from-output") {
            case.assert_returns(&version_from_output(&case.argument::<String>(0)));
        }
    }

    // runs-here: the host is a list of answers, and no CLI starts.
    #[tokio::test]
    async fn only_the_host_says_that_a_cli_is_missing() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "probe-agent") {
            let reply: Reply = case.argument(0);
            let asked: Arc<Mutex<Vec<_>>> = Arc::default();
            let calls = asked.clone();
            let run: HostCommandRunner = Arc::new(move |host_id, request| {
                lock(&calls).push(json!([host_id, request]));
                let result = reply.result(reply.stdout.clone().unwrap_or_default());
                Box::pin(async move { result })
            });
            let probe = probe_agent_on_host(&run, "host-1", "claude").await;
            case.assert_returns(&json!({
                "status": probe.status, "version": probe.version, "detail": probe.detail, "asked": *lock(&asked),
            }));
        }
    }

    #[derive(Deserialize)]
    #[serde(tag = "do", rename_all = "camelCase")]
    enum Step {
        Probe { host: String, cli: String },
        Forget { host: String },
        Settle,
    }

    // runs-here: the host is a list of answers, and no CLI starts.
    #[tokio::test]
    async fn asks_once_until_the_host_is_forgotten() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "spawn-agent-probe") {
            let replies: Vec<Reply> = case.argument(1);
            let asked: Arc<Mutex<Vec<String>>> = Arc::default();
            let calls = asked.clone();
            let probes = SpawnAgentProbe::new(Arc::new(move |host_id, request| {
                let mut calls = lock(&calls);
                let reply = &replies[calls.len().min(replies.len() - 1)];
                calls.push(format!("{host_id} {}", request.file));
                let result = reply.result(reply.stdout.clone().unwrap_or_default());
                Box::pin(async move {
                    settle().await;
                    result
                })
            }));
            let (mut answers, mut running) = (Vec::new(), Vec::new());
            for step in case
                .argument::<Vec<Step>>(0)
                .into_iter()
                .chain([Step::Settle])
            {
                match step {
                    Step::Probe { host, cli } => {
                        running.push(probes.probe(&host, &cli));
                        // It asks before the next step, as it does in the original.
                        tokio::task::yield_now().await;
                    }
                    Step::Forget { host } => probes.forget_host(&host),
                    Step::Settle => {
                        let mut settled = Vec::new();
                        for probe in running.drain(..) {
                            let probe = probe.await;
                            settled.push(json!([probe.status, probe.version]));
                        }
                        answers.push(settled);
                    }
                }
            }
            case.assert_returns(&json!({ "asked": *lock(&asked), "answers": answers }));
        }
    }
}
