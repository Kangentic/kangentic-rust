//! One detection: the path from Settings, or else `PATH` and the known places, each asked for its version.

use std::sync::Arc;
use std::time::Duration;

use kangentic_shared_domain::js;
use kangentic_shared_types::{StoredCliTarget, StoredWslCliTarget, StoredWslCliTargetKind};

use super::{AgentInfo, Detected, Detector};
use crate::agent::cli::agent_probe_store::{
    ProbeFileIdentity, ProbeKey, RememberedProbe, RememberedProbeOutcome, read_probe_file_identity,
};
use crate::agent::cli::cli_target::{
    CliPlace, CliRunError, CliTarget, RunVariables, WslCliPath, WslCliPlace, parse_wsl_cli_path,
};
use crate::agent::cli::exec_version::{VersionLaunch, VersionRequest, exec_version};
use crate::agent::cli::npm_shim_target::{NpmShims, is_npm_shim_candidate};
use crate::agent::lines_of;
use crate::agent::wsl_distro::describe_wsl_failure;
use crate::blocking;
use crate::files::Files;
use crate::shared::child_env::{child_process_env, variable};
use crate::utility_process::off_main_exec::{ExecError, ExecOptions, ExecOutput};
use crate::{Platform, clock::Clock};

const WSL_PROBE_TIMEOUT: Duration = Duration::from_secs(30);
/// For a CLI that did not answer in the usual time.
const SLOW_PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_PATH_MATCHES_PER_CANDIDATE: usize = 4;
const PROBE_DETAIL_MAX_LENGTH: usize = 200;

const NOT_CACHED_NOTE: &str = "A probe failed for a reason that says nothing about the install, so this result is not kept and the next detection probes again.";
const REPLACED_NOT_CACHED_NOTE: &str = "The CLI found earlier changed on disk, and an update may still be replacing it, so this result is not kept and the next detection probes again.";

/// `DetectionWalk`
#[derive(Default)]
pub(super) struct Walk {
    pub(super) allow_remembered: bool,
    /// CLIs whose answer in the store is of this launch, and as good as one asked for now.
    pub(super) of_this_launch: Vec<String>,
    /// For a look ahead: the CLIs it asked that the store had no answer of.
    pub(super) asked_first: Option<Vec<String>>,
    /// Whether an answer of the store was taken.
    pub(super) used_memory: bool,
    pub(super) after_replacement: bool,
}

impl Walk {
    /// `notCachedNoteOf(transient, walk)`: why a NOT FOUND is not kept.
    const fn not_cached_note(&self, is_transient: bool) -> Option<&'static str> {
        if is_transient {
            Some(NOT_CACHED_NOTE)
        } else if self.after_replacement {
            Some(REPLACED_NOT_CACHED_NOTE)
        } else {
            None
        }
    }
}

/// `VersionProbe`, one that gave a version.
struct Answered {
    version: String,
    remembered: bool,
}

impl Answered {
    /// `describeVersion(probe)`
    fn description(&self) -> String {
        if self.remembered {
            format!("{}, remembered from an earlier launch", self.version)
        } else {
            self.version.clone()
        }
    }
}

#[derive(Clone, Copy)]
enum FailureReason {
    Missing,
    ProbeFailed,
    EmptyOutput,
    UnrecognizedOutput,
}

/// `VersionProbe`, one that did not.
struct Unanswered {
    reason: FailureReason,
    detail: String,
    /// It says nothing about the install.
    transient: bool,
}

impl Unanswered {
    /// `probeFailed(error)`
    fn probe_failed(error: &ExecError) -> Self {
        Self {
            reason: FailureReason::ProbeFailed,
            detail: describe_probe_error(error),
            transient: is_host_unanswered(error),
        }
    }

    /// `describeProbeFailure(probe)`
    fn description(&self) -> String {
        let detail = &self.detail;
        match self.reason {
            FailureReason::Missing => "the file does not exist on disk".to_owned(),
            FailureReason::ProbeFailed => format!("its --version probe failed ({detail})"),
            FailureReason::EmptyOutput => {
                "its --version exited without printing anything".to_owned()
            }
            FailureReason::UnrecognizedOutput => format!(
                "its --version output did not match this agent (likely a different tool publishing the same name): \"{detail}\""
            ),
        }
    }
}

/// `isHostUnanswered(error)`
const fn is_host_unanswered(error: &ExecError) -> bool {
    matches!(
        error,
        ExecError::HostTimeout { .. } | ExecError::HostExited(_)
    )
}

/// `isProbeTimeout(error)`
fn is_probe_timeout(error: &ExecError) -> bool {
    matches!(error, ExecError::Failed(failure) if failure.killed && failure.signal.is_some())
}

/// `describeProbeError(error)`
fn describe_probe_error(error: &ExecError) -> String {
    let ExecError::Failed(failure) = error else {
        return first_line(&error.to_string());
    };
    if let Some(signal) = failure.signal.as_ref().filter(|_| failure.killed) {
        return format!("timed out ({signal})");
    }
    let code = match (failure.exit_code, &failure.code) {
        (Some(code), _) => format!("exit code {code}"),
        (None, Some(code)) => code.clone(),
        (None, None) => return first_line(&failure.message),
    };
    let stderr_line = first_informative_line(&failure.stderr);
    if stderr_line.is_empty() {
        code
    } else {
        format!("{code}: {stderr_line}")
    }
}

/// `firstInformativeLine(stderr)`
fn first_informative_line(stderr: &str) -> String {
    let lines: Vec<&str> = lines_of(stderr)
        .map(js::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let names_an_error = |line: &&&str| line.to_ascii_lowercase().contains("error");
    let line = lines.iter().find(names_an_error).or_else(|| lines.first());
    truncate(line.copied().unwrap_or_default())
}

/// `firstLine(text)`
fn first_line(text: &str) -> String {
    let line = lines_of(text).map(js::trim).find(|line| !line.is_empty());
    truncate(line.unwrap_or_default())
}

/// `truncate(text)`
fn truncate(text: &str) -> String {
    if js::length(text) > PROBE_DETAIL_MAX_LENGTH {
        format!("{}...", js::first_units(text, PROBE_DETAIL_MAX_LENGTH))
    } else {
        text.to_owned()
    }
}

/// What a CLI printed, or else what it printed as errors.
fn printed(output: &ExecOutput) -> &str {
    let stdout = js::trim(&output.stdout);
    if stdout.is_empty() {
        js::trim(&output.stderr)
    } else {
        stdout
    }
}

/// `new Date().toISOString()`
fn now(clock: &dyn Clock) -> String {
    jiff::Timestamp::from_millisecond(clock.now_ms())
        .map(js::to_iso_string)
        .unwrap_or_default()
}

/// `probeFilesOf(candidatePath, launch)`: every file the answer depends on, or `None` when one is not there.
fn probe_files_of(
    files: &dyn Files,
    platform: Platform,
    candidate_path: &str,
    launch: Option<&VersionLaunch>,
) -> Option<Vec<ProbeFileIdentity>> {
    let mut identities = vec![read_probe_file_identity(files, candidate_path)?];
    let shim_target = is_npm_shim_candidate(candidate_path)
        .then(|| NpmShims::new(files, platform).npm_shim_target_path(candidate_path))
        .flatten();
    let launch_file = launch.map(|launch| launch.file.clone());
    for dependency in [shim_target, launch_file].into_iter().flatten() {
        if !dependency.is_empty() {
            identities.push(read_probe_file_identity(files, &dependency)?);
        }
    }
    Some(identities)
}

fn detected(info: AgentInfo, keep: bool) -> Arc<Detected> {
    Arc::new(Detected {
        info: Arc::new(info),
        identity: None,
        keep,
    })
}

impl Detector {
    /// `performDetection(overridePath, walk)`
    pub(super) async fn perform_detection(
        &self,
        override_path: &str,
        walk: &mut Walk,
    ) -> Arc<Detected> {
        if override_path.is_empty() {
            return self.detect_on_this_computer(walk).await;
        }
        if let Some(wsl_cli) = parse_wsl_cli_path(Some(override_path), self.services.platform) {
            return self.detect_wsl_override(override_path, wsl_cli, walk).await;
        }
        let name = &self.config.binary_name;
        let failure = match self.probe_version(override_path, walk).await {
            Ok(probe) => {
                let version = probe.description();
                tracing::info!(
                    "[agent-detect] {name}: found via override {override_path} ({version})"
                );
                return self.found_at(override_path, probe.version).await;
            }
            Err(failure) => failure,
        };
        let note = walk.not_cached_note(failure.transient);
        tracing::warn!(
            "[agent-detect] {name}: override {override_path} did not produce a version ({}){}",
            failure.detail,
            note.map(|note| format!(". {note}")).unwrap_or_default(),
        );
        let info = AgentInfo {
            path: Some(override_path.to_owned()),
            detection_error: Some(failure.detail),
            ..AgentInfo::default()
        };
        detected(info, note.is_none())
    }

    /// The names on `PATH`, then the known places.
    async fn detect_on_this_computer(&self, walk: &mut Walk) -> Arc<Detected> {
        let name = &self.config.binary_name;
        let mut summaries = Vec::new();
        let mut saw_transient_failure = false;
        for candidate in std::iter::once(name).chain(&self.config.binary_aliases) {
            let matches = self.resolve_path_matches(candidate).await;
            let (mut probed, mut dead_shims, mut untried) = (0, 0, 0);
            for path in &matches {
                if probed >= MAX_PATH_MATCHES_PER_CANDIDATE {
                    untried += 1;
                    continue;
                }
                if let Some(target) = self.missing_shim_target(path).await {
                    dead_shims += 1;
                    tracing::warn!(
                        "[agent-detect] {name}: \"{candidate}\" matched {path}, an npm shim whose target {target} does not exist; skipping it without a version probe."
                    );
                    continue;
                }
                probed += 1;
                match self.probe_version(path, walk).await {
                    Ok(probe) => {
                        let version = probe.description();
                        tracing::info!(
                            "[agent-detect] {name}: found via PATH at {path} ({version})"
                        );
                        return self.found_at(path, probe.version).await;
                    }
                    Err(failure) => {
                        saw_transient_failure |= failure.transient;
                        tracing::warn!(
                            "[agent-detect] {name}: \"{candidate}\" resolved to {path} but {}; trying the next match.",
                            failure.description(),
                        );
                    }
                }
            }
            if matches.is_empty() {
                continue;
            }
            let mut summary = format!(
                "{candidate}: {} found, {probed} probed, {dead_shims} skipped as dead npm shims",
                matches.len(),
            );
            if untried > 0 {
                summary.push_str(&format!(
                    ", {untried} beyond the cap of {MAX_PATH_MATCHES_PER_CANDIDATE} not tried"
                ));
            }
            summaries.push(summary);
        }
        let fallback_paths = &self.config.fallback_paths;
        let mut existing = 0;
        for path in fallback_paths {
            if !self.exists(path).await {
                continue;
            }
            existing += 1;
            match self.probe_version(path, walk).await {
                Ok(probe) => {
                    let version = probe.description();
                    tracing::info!("[agent-detect] {name}: found via fallback {path} ({version})");
                    return self.found_at(path, probe.version).await;
                }
                Err(failure) => saw_transient_failure |= failure.transient,
            }
        }
        let note = walk.not_cached_note(saw_transient_failure);
        tracing::warn!(
            "[agent-detect] {name}: NOT FOUND. PATH had {} segments; PATH matches tried: {}; {existing}/{} fallback paths existed but failed version probe; {} did not exist on disk. Configure cliPath in Settings if installed elsewhere.{}",
            self.path_segment_count(),
            if summaries.is_empty() {
                "none".to_owned()
            } else {
                summaries.join("; ")
            },
            fallback_paths.len(),
            fallback_paths.len() - existing,
            note.map(|note| format!(" {note}")).unwrap_or_default(),
        );
        detected(AgentInfo::default(), note.is_none())
    }

    fn path_segment_count(&self) -> usize {
        let platform = self.services.platform;
        let environment = (self.services.environment)();
        let path = variable(&environment, "PATH", platform).unwrap_or_default();
        let delimiter = if platform.is_windows() { ';' } else { ':' };
        path.split(delimiter)
            .filter(|segment| !segment.is_empty())
            .count()
    }

    /// `resolvePathMatches(candidate)`: each path once. On Windows its case does not matter.
    async fn resolve_path_matches(&self, candidate: &str) -> Vec<String> {
        let found = (self.services.look_up)(candidate.to_owned()).await;
        let is_windows = self.services.platform.is_windows();
        let mut seen = std::collections::HashSet::new();
        found
            .into_iter()
            .filter(|path| {
                seen.insert(if is_windows {
                    path.to_lowercase()
                } else {
                    path.clone()
                })
            })
            .collect()
    }

    async fn missing_shim_target(&self, path: &str) -> Option<String> {
        if !is_npm_shim_candidate(path) {
            return None;
        }
        let (files, platform) = (Arc::clone(&self.services.files), self.services.platform);
        let path = path.to_owned();
        blocking(move || NpmShims::new(&*files, platform).missing_npm_shim_target(&path)).await
    }

    /// `foundAt(cliPath, version)`
    async fn found_at(&self, cli_path: &str, version: String) -> Arc<Detected> {
        let (identities, path) = (Arc::clone(&self.services.identities), cli_path.to_owned());
        let identity = blocking(move || identities.record(&path)).await;
        Arc::new(Detected {
            info: Arc::new(AgentInfo {
                found: true,
                path: Some(cli_path.to_owned()),
                version: Some(version),
                ..AgentInfo::default()
            }),
            identity,
            keep: true,
        })
    }

    /// `probeKey(candidatePath)`
    fn probe_key(&self, candidate_path: &str) -> ProbeKey {
        ProbeKey {
            detector: self.config.binary_name.clone(),
            args: self.config.version_args().join(" "),
            path: candidate_path.to_owned(),
        }
    }

    fn record_probe(
        &self,
        key: ProbeKey,
        files: Vec<ProbeFileIdentity>,
        outcome: RememberedProbeOutcome,
    ) {
        self.services.store.record_probe(RememberedProbe {
            detector: key.detector,
            args: key.args,
            path: key.path,
            files,
            outcome,
            probed_at: now(&*self.services.clock),
        });
    }

    /// `detectWslOverride(overridePath, wslCli, walk)`
    async fn detect_wsl_override(
        &self,
        override_path: &str,
        wsl_cli: WslCliPath,
        walk: &mut Walk,
    ) -> Arc<Detected> {
        let name = &self.config.binary_name;
        let WslCliPath {
            distro,
            linux_cli_path,
        } = wsl_cli;
        let here = AgentInfo {
            path: Some(override_path.to_owned()),
            cli_target: Some(StoredCliTarget::StoredWslCliTarget(StoredWslCliTarget {
                kind: StoredWslCliTargetKind::Wsl,
                distro: distro.clone(),
                home_linux: None,
                home_unc: None,
                unc_root: None,
                env: None,
                linux_cli_path: None,
            })),
            ..AgentInfo::default()
        };
        let found = |version: String| AgentInfo {
            found: true,
            version: Some(version),
            ..here.clone()
        };
        let not_found = |detail: String| AgentInfo {
            detection_error: Some(detail),
            ..here.clone()
        };
        if !self.config.supports_wsl_cli {
            tracing::warn!(
                "[agent-detect] {name}: override {override_path} is a WSL path, and {name} does not run from WSL"
            );
            let info = AgentInfo {
                unsupported_target: true,
                ..here
            };
            return detected(info, true);
        }
        let key = self.probe_key(override_path);
        if walk.allow_remembered
            && let Some(stored) = self.services.store.remembered_probe(&key).await
        {
            walk.used_memory = true;
            let info = match stored.outcome {
                RememberedProbeOutcome::Version { version, .. } => found(version),
                RememberedProbeOutcome::Failure { detail, .. } => not_found(detail),
            };
            return detected(info, true);
        }
        let facts = match self.services.distros.resolve_facts(&distro).await {
            Ok(facts) => facts,
            Err(error) => {
                tracing::warn!(
                    "[agent-detect] {name}: could not read WSL distro {distro} for {override_path} ({error})"
                );
                return detected(not_found(error.to_string()), false);
            }
        };
        let place = CliPlace::Wsl(WslCliPlace {
            distro: distro.clone(),
            facts,
            linux_cli_path: None,
        });
        let target = CliTarget::new(place, linux_cli_path);
        let output = match self.run_in_distro(&target).await {
            Ok(output) => output,
            Err(error) => {
                let (detail, transient) = match &error {
                    CliRunError::Exec(error) => {
                        (describe_wsl_failure(error), is_host_unanswered(error))
                    }
                    other => (other.to_string(), false),
                };
                let detail = truncate(&detail);
                let description =
                    format!("{override_path} failed its version probe in WSL ({detail})");
                return self.wsl_override_not_found(&description, not_found(detail), transient);
            }
        };
        let raw = printed(&output);
        let parsed = Some(raw).filter(|raw| !raw.is_empty());
        let parsed = parsed.and_then(|raw| (self.config.parse_version)(raw));
        if let Some(version) = parsed.filter(|version| !version.is_empty()) {
            let linux_cli_path = target.linux_cli_path();
            tracing::info!(
                "[agent-detect] {name}: found in WSL {distro} at {linux_cli_path} ({version})"
            );
            self.record_probe(
                key,
                Vec::new(),
                RememberedProbeOutcome::version(version.clone()),
            );
            return detected(found(version), true);
        }
        let detail = if raw.is_empty() {
            "empty output".to_owned()
        } else {
            let detail = first_line(raw);
            self.record_probe(
                key,
                Vec::new(),
                RememberedProbeOutcome::failure(detail.clone()),
            );
            detail
        };
        let description = format!("{override_path} did not produce a version ({detail})");
        self.wsl_override_not_found(&description, not_found(detail), raw.is_empty())
    }

    /// Asks the CLI in its distro.
    async fn run_in_distro(&self, target: &CliTarget) -> Result<ExecOutput, CliRunError> {
        let args = self.config.version_args();
        let targets = &self.services.targets;
        let invocation = targets.cli_invocation_for_target(target, &args, &RunVariables::new())?;
        let options = ExecOptions {
            env: Some(child_process_env([("WSL_UTF8", Some("1"))])),
            timeout: Some(WSL_PROBE_TIMEOUT),
            windows_hide: true,
            ..ExecOptions::default()
        };
        let off_main = &self.services.off_main;
        let run = off_main.exec_file_async(&invocation.file, &invocation.args, options);
        Ok(run.await?)
    }

    /// `wslOverrideNotFound(description, result, transient)`
    fn wsl_override_not_found(
        &self,
        description: &str,
        info: AgentInfo,
        transient: bool,
    ) -> Arc<Detected> {
        let note = if transient {
            format!(". {NOT_CACHED_NOTE}")
        } else {
            String::new()
        };
        tracing::warn!(
            "[agent-detect] {}: {description}{note}",
            self.config.binary_name
        );
        detected(info, !transient)
    }

    /// The files a probe's answer depends on, when the store wants them.
    async fn files_of(
        &self,
        candidate_path: &str,
        launch: Option<&VersionLaunch>,
    ) -> Option<Vec<ProbeFileIdentity>> {
        let (files, platform) = (Arc::clone(&self.services.files), self.services.platform);
        let (path, launch) = (candidate_path.to_owned(), launch.cloned());
        blocking(move || probe_files_of(&*files, platform, &path, launch.as_ref())).await
    }

    /// `probeVersion(candidatePath, walk)`
    async fn probe_version(
        &self,
        candidate_path: &str,
        walk: &mut Walk,
    ) -> Result<Answered, Unanswered> {
        if !self.exists(candidate_path).await {
            return Err(Unanswered {
                reason: FailureReason::Missing,
                detail: "the file does not exist on disk".to_owned(),
                transient: false,
            });
        }
        let launch = match self.config.version_launch.clone() {
            Some(find) => {
                let path = candidate_path.to_owned();
                blocking(move || find(&path)).await
            }
            None => None,
        };
        let store = &self.services.store;
        let files_before = if store.is_enabled() {
            self.files_of(candidate_path, launch.as_ref()).await
        } else {
            None
        };
        let is_of_this_launch = walk
            .of_this_launch
            .iter()
            .any(|path| path == candidate_path);
        let takes_stored = walk.allow_remembered || is_of_this_launch;
        if (takes_stored || walk.asked_first.is_some())
            && let Some(files_before) = &files_before
        {
            let stored = store
                .remembered_probe(&self.probe_key(candidate_path))
                .await
                .filter(|stored| stored.files == *files_before);
            if stored.is_none()
                && let Some(asked_first) = &mut walk.asked_first
            {
                asked_first.push(candidate_path.to_owned());
            }
            if let Some(stored) = stored.filter(|_| takes_stored) {
                walk.used_memory |= !is_of_this_launch;
                return match stored.outcome {
                    RememberedProbeOutcome::Version { version, .. } => Ok(Answered {
                        version,
                        remembered: !is_of_this_launch,
                    }),
                    RememberedProbeOutcome::Failure { detail, .. } => Err(Unanswered {
                        reason: FailureReason::UnrecognizedOutput,
                        detail,
                        transient: false,
                    }),
                };
            }
        }
        let output = self.run_probe(candidate_path, launch.as_ref()).await;
        let output = output.map_err(|error| Unanswered::probe_failed(&error))?;
        let raw = printed(&output);
        if raw.is_empty() {
            return Err(Unanswered {
                reason: FailureReason::EmptyOutput,
                detail: "empty output".to_owned(),
                transient: true,
            });
        }
        let parsed = (self.config.parse_version)(raw).filter(|version| !version.is_empty());
        let answer = parsed.ok_or_else(|| first_line(raw));
        if let Some(files_before) = files_before {
            let files_after = self.files_of(candidate_path, launch.as_ref()).await;
            if files_after.as_ref() == Some(&files_before) {
                let outcome = match &answer {
                    Ok(version) => RememberedProbeOutcome::version(version.clone()),
                    Err(detail) => RememberedProbeOutcome::failure(detail.clone()),
                };
                self.record_probe(self.probe_key(candidate_path), files_before, outcome);
            }
        }
        match answer {
            Ok(version) => Ok(Answered {
                version,
                remembered: false,
            }),
            Err(detail) => Err(Unanswered {
                reason: FailureReason::UnrecognizedOutput,
                detail,
                transient: false,
            }),
        }
    }

    /// Asks a CLI, and once more with more time when it was too slow.
    async fn run_probe(
        &self,
        candidate_path: &str,
        launch: Option<&VersionLaunch>,
    ) -> Result<ExecOutput, ExecError> {
        let request = VersionRequest {
            timeout: None,
            args: self.config.version_args.as_deref(),
            launch,
        };
        let services = &self.services;
        let ask = |request| {
            exec_version(
                &services.off_main,
                candidate_path,
                request,
                services.platform,
            )
        };
        match ask(request).await {
            Err(error) if is_probe_timeout(&error) => {
                ask(VersionRequest {
                    timeout: Some(SLOW_PROBE_TIMEOUT),
                    ..request
                })
                .await
            }
            result => result,
        }
    }
}
