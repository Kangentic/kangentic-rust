//! `distro-sessions.ts`: the sessions of an OpenCode in a WSL distribution or on a host. Its database cannot be read
//! from here, so the CLI is asked.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_util::FutureExt as _;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, CliTargets, ExecCliOptions, cli_path_for_target,
};
use kangentic_agent_common::{Platform, SharedAnswer};
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::messages::{
    OpenCodeRemoteMessageEntry, open_code_v2_created_ms, open_code_v2_message_entry,
};
use super::remote::message_entry;
use super::version::is_open_code_v2;
use crate::js;

const VERSION_TIMEOUT: Duration = Duration::from_secs(15);
const VERSION_MAX_BUFFER: usize = 64 * 1024;
const LIST_TIMEOUT: Duration = Duration::from_secs(15);
const LIST_MAX_BUFFER: usize = 4 * 1024 * 1024;
const EXPORT_TIMEOUT: Duration = Duration::from_secs(30);
const EXPORT_MAX_BUFFER: usize = 64 * 1024 * 1024;
const CAPTURE_ATTEMPTS: u32 = 10;
const CAPTURE_INTERVAL: Duration = Duration::from_secs(1);

/// `DistroOpenCodeSession`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DistroOpenCodeSession {
    pub id: String,
    pub directory: String,
    pub created: Number,
}

/// `isSessionId(value)`: safe as an argument, because it cannot start with a dash.
#[must_use]
pub fn is_open_code_session_id(value: &str) -> bool {
    let is_word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    value.bytes().next().is_some_and(is_word)
        && value.bytes().all(|byte| is_word(byte) || byte == b'-')
}

/// `parseOpenCodeSessionList(stdout)`. A CLI without a session prints nothing.
#[must_use]
pub fn parse_open_code_session_list(stdout: &str) -> Vec<DistroOpenCodeSession> {
    let Some(Value::Array(sessions)) = js::parse_json(js::trim(stdout)) else {
        return Vec::new();
    };
    let sessions = sessions.iter().filter_map(|session| {
        let text = |name| session.get(name).and_then(Value::as_str).map(str::to_owned);
        Some(DistroOpenCodeSession {
            id: text("id")?,
            directory: text("directory")?,
            created: js::number(session.get("created"))?,
        })
    });
    sessions.collect()
}

/// `parseOpenCodeExport(stdout)`: the messages of a conversation, from either OpenCode. The CLI prints a line before it.
#[must_use]
pub fn parse_open_code_export(stdout: &str) -> Vec<OpenCodeRemoteMessageEntry> {
    let export = stdout
        .find('{')
        .and_then(|start| js::parse_json(&stdout[start..]));
    let messages = export.and_then(|mut export| export.get_mut("messages").map(Value::take));
    let Some(Value::Array(messages)) = messages else {
        return Vec::new();
    };
    messages.into_iter().filter_map(exported_message).collect()
}

fn exported_message(message: Value) -> Option<OpenCodeRemoteMessageEntry> {
    if message["info"]["id"].is_string() && message["parts"].is_array() {
        return message_entry(message);
    }
    let record = message.as_object()?;
    let text = |name| record.get(name).and_then(Value::as_str);
    let created = open_code_v2_created_ms(record, Number::ZERO);
    open_code_v2_message_entry(text("id")?, text("type")?, created, record)
}

/// `sameDistroDirectory(left, right)`: a drive of Windows has no case.
fn is_same_directory(left: &str, right: &str) -> bool {
    let (left, right) = (left.trim_end_matches('/'), right.trim_end_matches('/'));
    if left.starts_with("/mnt/") && right.starts_with("/mnt/") {
        left.to_lowercase() == right.to_lowercase()
    } else {
        left == right
    }
}

/// `distroSessionListArgs(openCode2)`
#[must_use]
pub fn distro_session_list_args(open_code_2: bool) -> Vec<String> {
    let own_flag = if open_code_2 {
        "--standalone"
    } else {
        "--pure"
    };
    ["session", "list", "--format", "json", "-n", "25", own_flag]
        .map(str::to_owned)
        .into()
}

/// `distroSessionExportArgs(sessionId, openCode2)`
#[must_use]
pub fn distro_session_export_args(session_id: &str, open_code_2: bool) -> Vec<String> {
    let args = if open_code_2 {
        vec!["session", "export", session_id, "--standalone"]
    } else {
        vec!["export", session_id, "--pure"]
    };
    args.into_iter().map(str::to_owned).collect()
}

type IsVersion2 = SharedAnswer<Option<bool>>;

/// Asks the OpenCode in a distro or on a host, and remembers which version each one is.
pub struct DistroSessions {
    targets: Arc<CliTargets>,
    platform: Platform,
    versions: Mutex<HashMap<String, IsVersion2>>,
}

impl DistroSessions {
    #[must_use]
    pub fn new(targets: Arc<CliTargets>, platform: Platform) -> Self {
        Self {
            targets,
            platform,
            versions: Mutex::default(),
        }
    }

    fn versions(&self) -> MutexGuard<'_, HashMap<String, IsVersion2>> {
        self.versions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `isDistroOpenCodeV2(target, exec)`: `read_version` runs `--version` there when nobody asked this CLI before.
    /// `None` when the run failed, and then the next call asks again.
    pub async fn is_version_2_by<Read>(
        &self,
        target: &CliTarget,
        read_version: impl FnOnce() -> Read,
    ) -> Option<bool>
    where
        Read: Future<Output = Option<String>> + Send + 'static,
    {
        let place = match target.place() {
            CliPlace::Ssh(place) => format!("ssh:{}", place.host_id),
            CliPlace::Wsl(place) => place.distro.clone(),
        };
        let key = format!("{place}\0{}", target.linux_cli_path());
        let known = self.versions().get(&key).cloned();
        let answer = known.unwrap_or_else(|| {
            let read = read_version();
            let asked = async move {
                let printed = read.await?;
                Some(is_open_code_v2(Some(js::trim(&printed))))
            };
            let asked = asked.boxed().shared();
            // Two callers of the same moment run it once.
            self.versions().entry(key.clone()).or_insert(asked).clone()
        });
        let is_version_2 = answer.clone().await;
        if is_version_2.is_none() {
            let mut versions = self.versions();
            if versions.get(&key).is_some_and(|kept| kept.ptr_eq(&answer)) {
                versions.remove(&key);
            }
        }
        is_version_2
    }

    async fn is_version_2(&self, target: &CliTarget) -> Option<bool> {
        self.is_version_2_by(target, || {
            let (targets, target) = (Arc::clone(&self.targets), target.clone());
            async move {
                let options = ExecCliOptions {
                    timeout: VERSION_TIMEOUT,
                    max_buffer: Some(VERSION_MAX_BUFFER),
                    ..ExecCliOptions::default()
                };
                let args = ["--version".to_owned()];
                let run = targets.exec_cli_for_target(&target, &args, options).await;
                Some(run.ok()?.stdout)
            }
        })
        .await
    }

    /// `forgetDistroOpenCodeVersions()`
    pub fn forget_versions(&self) {
        self.versions().clear();
    }

    async fn output(
        &self,
        target: &CliTarget,
        args: &[String],
        cwd: &str,
        (timeout, max_buffer): (Duration, usize),
    ) -> Option<String> {
        let options = ExecCliOptions {
            cwd: Some(cwd.to_owned()),
            timeout,
            max_buffer: Some(max_buffer),
            env: None,
        };
        let run = self.targets.exec_cli_for_target(target, args, options);
        Some(run.await.ok()?.stdout)
    }

    /// `listDistroOpenCodeSessions(target, cwd)`: empty when the CLI cannot be asked, as every caller has it.
    pub async fn sessions(&self, target: &CliTarget, cwd: &str) -> Vec<DistroOpenCodeSession> {
        let Some(is_version_2) = self.is_version_2(target).await else {
            return Vec::new();
        };
        let args = distro_session_list_args(is_version_2);
        let printed = self.output(target, &args, cwd, (LIST_TIMEOUT, LIST_MAX_BUFFER));
        parse_open_code_session_list(&printed.await.unwrap_or_default())
    }

    /// `captureDistroOpenCodeSessionId(options)`: waits for the session a terminal's CLI makes for itself.
    pub async fn capture_session_id(
        &self,
        target: &CliTarget,
        cwd: &str,
        spawned_at_ms: i64,
    ) -> Option<String> {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a time in milliseconds is far below 2^53"
        )]
        let window = (spawned_at_ms - 5_000) as f64..=(spawned_at_ms + 30_000) as f64;
        let directory = cli_path_for_target(cwd, Some(target.place()), self.platform);
        for attempt in 1..=CAPTURE_ATTEMPTS {
            let sessions = self.sessions(target, cwd).await;
            let own = sessions.into_iter().filter(|session| {
                window.contains(&session.created.get())
                    && is_same_directory(&session.directory, &directory)
            });
            // The first of the newest.
            let newest =
                own.min_by(|left, right| right.created.get().total_cmp(&left.created.get()));
            if let Some(session) = newest.filter(|session| is_open_code_session_id(&session.id)) {
                return Some(session.id);
            }
            if attempt < CAPTURE_ATTEMPTS {
                tokio::time::sleep(CAPTURE_INTERVAL).await;
            }
        }
        None
    }

    /// `exportDistroOpenCodeSession(target, sessionId, cwd)`: empty when the CLI cannot be asked, as every caller has
    /// it.
    pub async fn export(
        &self,
        target: &CliTarget,
        session_id: &str,
        cwd: &str,
    ) -> Vec<OpenCodeRemoteMessageEntry> {
        if !is_open_code_session_id(session_id) {
            return Vec::new();
        }
        let Some(is_version_2) = self.is_version_2(target).await else {
            return Vec::new();
        };
        let args = distro_session_export_args(session_id, is_version_2);
        let printed = self.output(target, &args, cwd, (EXPORT_TIMEOUT, EXPORT_MAX_BUFFER));
        let printed = printed.await.unwrap_or_default();
        // A long conversation takes a while to parse.
        let parsed = tokio::task::spawn_blocking(move || parse_open_code_export(&printed));
        parsed.await.unwrap_or_default()
    }
}
