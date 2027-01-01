//! `help-features.ts`: the flags a Codex lists in its own help.
//!
//! An older Codex exits on a flag it does not know, so a flag that came later is only passed where the help
//! lists it.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::{join_all, try_join};
use kangentic_agent_common::agent::cli::cli_target::{CliTargets, SshCliPlace};
use kangentic_agent_common::agent::host_files::{HostCommandRequest, HostCommandResult};
use kangentic_agent_common::js_regex::{JsRegex, escape};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::{Platform, SharedAnswer};
use kangentic_agent_launch::bounded::bounded_wait;
use kangentic_agent_launch::launch::shim_family_key;

use super::permissions::APPROVE_FOR_ME_FLAG;
use crate::help::{HelpRuns, help_args};
use crate::shared::{filled, js_regex, locked, share};

const HELP_TIMEOUT: Duration = Duration::from_secs(5);
const HOST_HELP_TIMEOUT_MS: u64 = 15_000;

/// `CodexHelpFeatures`: what the help of one Codex lists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CodexHelpFeatures {
    /// `codex --help` lists `--model`.
    pub model_override: bool,
    /// `codex --help` lists `--approve-for-me`, which `codex resume` takes too.
    pub approve_for_me: bool,
    /// `codex exec --help` lists `--approve-for-me`.
    pub exec_approve_for_me: bool,
}

impl CodexHelpFeatures {
    fn of(help_text: &str, exec_help_text: &str) -> Self {
        Self {
            model_override: help_lists_model_flag(help_text),
            approve_for_me: help_lists_flag(help_text, APPROVE_FOR_ME_FLAG),
            exec_approve_for_me: help_lists_flag(exec_help_text, APPROVE_FOR_ME_FLAG),
        }
    }
}

/// `helpListsModelFlag(helpText)`: whether it names a `--model` or `-m` that takes a value.
#[must_use]
pub fn help_lists_model_flag(help_text: &str) -> bool {
    js_regex!(r"--model\s+<|--model\s+[A-Za-z]|-m\s+<|-m\s+[A-Za-z]").is_match(help_text)
}

/// `helpListsFlag(helpText, flag)`: whether `flag` is an option of its own. A description that names it is
/// indented further.
#[must_use]
pub fn help_lists_flag(help_text: &str, flag: &str) -> bool {
    let pattern = format!(r"^ {{1,8}}(?:-\w, )?{}(?=[ \t\r]|$)", escape(flag));
    JsRegex::new(&pattern, "m").is_match(help_text)
}

/// `None` when the help could not be read.
type Features = Option<CodexHelpFeatures>;

#[derive(Default)]
struct Kept {
    features: HashMap<String, CodexHelpFeatures>,
    /// The reads that run, each with its number.
    reads: HashMap<String, (u64, SharedAnswer<Features>)>,
    last_read: u64,
    /// The version of each host's Codex, with what its help lists.
    hosts: HashMap<String, (String, CodexHelpFeatures)>,
}

/// `CodexHelpFeaturesCache`: one read for each Codex and each host. The files npm makes for one program share
/// theirs.
#[derive(Clone)]
pub struct CodexHelpFeaturesCache {
    runs: HelpRuns,
    kept: Arc<Mutex<Kept>>,
}

impl fmt::Debug for CodexHelpFeaturesCache {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CodexHelpFeaturesCache")
            .finish_non_exhaustive()
    }
}

impl CodexHelpFeaturesCache {
    #[must_use]
    pub fn new(off_main: Arc<OffMain>, targets: Arc<CliTargets>, platform: Platform) -> Self {
        let runs = HelpRuns {
            off_main,
            targets,
            platform,
            timeout: HELP_TIMEOUT,
        };
        Self {
            runs,
            kept: Arc::default(),
        }
    }

    fn key(&self, cli_path: &str) -> String {
        shim_family_key(cli_path, self.runs.platform)
    }

    /// `featuresFor(cliPath)`: `None` when nothing has read it.
    #[must_use]
    pub fn features_for(&self, cli_path: &str) -> Option<CodexHelpFeatures> {
        locked(&self.kept)
            .features
            .get(&self.key(cli_path))
            .copied()
    }

    /// `featuresForHost(hostId)`
    #[must_use]
    pub fn features_for_host(&self, host_id: &str) -> Option<CodexHelpFeatures> {
        locked(&self.kept)
            .hosts
            .get(host_id)
            .map(|(_, features)| *features)
    }

    /// `read(cliPath)`: reads the help once. `None` when it cannot be read, which is not kept. Has to be called
    /// inside a tokio runtime, and the read goes on when nobody waits for it.
    pub fn read(&self, cli_path: &str) -> SharedAnswer<Features> {
        let key = self.key(cli_path);
        let mut kept = locked(&self.kept);
        if let Some(known) = kept.features.get(&key).copied() {
            return share(std::future::ready(Some(known)));
        }
        if let Some((_, running)) = kept.reads.get(&key) {
            return running.clone();
        }
        kept.last_read += 1;
        let number = kept.last_read;
        let (cache, its_key, path) = (self.clone(), key.clone(), cli_path.to_owned());
        let read = share(async move {
            let features = cache.read_now(&path).await;
            let mut kept = locked(&cache.kept);
            // `forget` took the read away when the program changed under it.
            if kept
                .reads
                .get(&its_key)
                .is_some_and(|(running, _)| *running == number)
            {
                kept.reads.remove(&its_key);
                if let Some(features) = features {
                    kept.features.insert(its_key, features);
                }
            }
            features
        });
        kept.reads.insert(key, (number, read.clone()));
        read
    }

    async fn read_now(&self, cli_path: &str) -> Features {
        let target = self
            .runs
            .targets
            .resolve_cli_target(Some(cli_path), true)
            .await
            .ok()?;
        let (runs, path, its_target) = (self.runs.clone(), cli_path.to_owned(), target.clone());
        // No help of `exec` counts as one without the flag. It goes on when the other help fails, and nobody
        // waits for it then.
        let exec_help_text = share(async move {
            let help_text = runs.read(&path, its_target.as_ref(), &["exec"]).await;
            help_text.unwrap_or_default()
        });
        let help_text = self.runs.read(cli_path, target.as_ref(), &[]).await.ok()?;
        Some(CodexHelpFeatures::of(&help_text, &exec_help_text.await))
    }

    /// `readOnHost(place, version)`: reads the help of the Codex on a host, once for each version.
    pub async fn read_on_host(&self, place: &SshCliPlace, version: &str) {
        {
            let mut kept = locked(&self.kept);
            if kept
                .hosts
                .get(&place.host_id)
                .is_some_and(|(known, _)| known == version)
            {
                return;
            }
            kept.hosts.remove(&place.host_id);
        }
        let Some(files) = &place.files else {
            return;
        };
        let run = |subcommand: &[&str]| {
            files.run_command(HostCommandRequest {
                file: "codex".to_owned(),
                args: help_args(subcommand),
                cwd: None,
                env: None,
                stdin: None,
                stdin_close_after_reply_id: None,
                timeout_ms: HOST_HELP_TIMEOUT_MS,
            })
        };
        let Ok((help, exec_help)) = try_join(run(&[]), run(&["exec"])).await else {
            return;
        };
        let printed = |result: HostCommandResult| {
            let failed = filled(result.error.as_deref()).is_some()
                || result.timed_out
                || result.code != Some(0);
            (!failed).then_some(result.stdout)
        };
        let Some(help_text) = printed(help) else {
            return;
        };
        let features = CodexHelpFeatures::of(&help_text, &printed(exec_help).unwrap_or_default());
        let entry = (version.to_owned(), features);
        locked(&self.kept)
            .hosts
            .insert(place.host_id.clone(), entry);
    }

    /// `settle(cliPaths, timeoutMs)`: reads each path that is unread, and waits for them.
    pub async fn settle(&self, cli_paths: &[&str], timeout: Duration) {
        let unread = cli_paths
            .iter()
            .filter(|path| self.features_for(path).is_none());
        let pending: Vec<_> = unread.map(|path| self.read(path)).collect();
        if !pending.is_empty() {
            bounded_wait(join_all(pending), timeout).await;
        }
    }

    /// `forget(cliPath)`: the program changed on disk.
    pub fn forget(&self, cli_path: &str) {
        let key = self.key(cli_path);
        let mut kept = locked(&self.kept);
        kept.features.remove(&key);
        kept.reads.remove(&key);
    }

    /// `clear()`: forgets everything but the hosts.
    pub fn clear(&self) {
        let mut kept = locked(&self.kept);
        kept.features.clear();
        kept.reads.clear();
    }
}
