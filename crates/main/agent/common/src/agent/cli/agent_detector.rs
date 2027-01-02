//! `agent-detector.ts`: finding an agent's CLI and its version, and seeing when an update replaces it.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use indexmap::IndexMap;

use tokio::time::Instant;

use kangentic_shared_types::StoredCliTarget;

use super::agent_probe_store::AgentProbeStore;
use super::cli_identity::{CliIdentities, CliIdentitySinceDetection};
use super::cli_target::{CliTargets, ReadEnvironment, parse_wsl_cli_path};
use super::exec_version::VersionLaunch;
use super::npm_shim_target::NpmShims;
use super::which::{ProgramLookup, look_up_on_path};
use crate::agent::wsl_distro::WslDistros;
use crate::clock::Clock;
use crate::files::{FileIdentity, Files};
use crate::shared::child_env::process_environment;
use crate::utility_process::off_main_cli::OffMain;
use crate::{Platform, SharedAnswer, blocking, lock, share};

mod walk;
use walk::Walk;

/// How long an update has to finish.
const PROGRAM_WAIT: Duration = Duration::from_secs(15);
const PROGRAM_POLL: Duration = Duration::from_millis(100);

/// `AgentInfo` of `src/main/agent/agent-adapter.ts`
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentInfo {
    pub found: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    /// The place the CLI is in, when it is not this computer.
    pub cli_target: Option<StoredCliTarget>,
    /// Why the path in Settings gave no version.
    pub detection_error: Option<String>,
    /// The path leads to a place this agent does not run from.
    pub unsupported_target: bool,
    /// The answer is one of an earlier launch.
    pub remembered: bool,
}

/// `DetectOptions` of `src/main/agent/agent-adapter.ts`
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DetectOptions {
    /// An answer of an earlier launch will do, such as for a list.
    pub allow_remembered: bool,
    /// Nobody uses the agent yet. The CLI is asked now, so that its first start need not wait for that, and the answer
    /// given here says nothing. The original has no such look.
    pub ahead: bool,
}

/// Reads the version out of what a CLI printed. `None` for the output of another tool.
pub type ParseVersion = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Finds the program to ask in place of the CLI at a path. It may block.
pub type FindVersionLaunch = Arc<dyn Fn(&str) -> Option<VersionLaunch> + Send + Sync>;

/// `AgentDetectorConfig`: what is an agent's own.
#[derive(Clone)]
pub struct AgentDetectorConfig {
    pub binary_name: String,
    /// Other names of the CLI, tried in order.
    pub binary_aliases: Vec<String>,
    /// Whole paths, tried when `PATH` has nothing.
    pub fallback_paths: Vec<String>,
    pub parse_version: ParseVersion,
    /// In place of `--version`.
    pub version_args: Option<Vec<String>>,
    pub version_launch: Option<FindVersionLaunch>,
    pub supports_wsl_cli: bool,
}

impl AgentDetectorConfig {
    #[must_use]
    pub fn new(binary_name: impl Into<String>, parse_version: ParseVersion) -> Self {
        Self {
            binary_name: binary_name.into(),
            binary_aliases: Vec::new(),
            fallback_paths: Vec::new(),
            parse_version,
            version_args: None,
            version_launch: None,
            supports_wsl_cli: false,
        }
    }

    /// `versionArgs ?? ['--version']`
    fn version_args(&self) -> Vec<String> {
        let ask_for_version = || vec!["--version".to_owned()];
        self.version_args.clone().unwrap_or_else(ask_for_version)
    }
}

/// Hears that a CLI the app had only remembered was found for real.
pub type FirstLiveDetectionListener = Arc<dyn Fn() + Send + Sync>;

/// Comes back once `PATH` and the agents' homes are the ones the app goes on with.
pub type WaitBeforeDetection = Arc<dyn Fn() -> BoxFuture<'static, ()> + Send + Sync>;

/// Hears the path of a CLI that was replaced.
pub type CliReplacedListener = Arc<dyn Fn(&str) + Send + Sync>;

/// What every detector of the app shares.
pub struct DetectionServices {
    pub files: Arc<dyn Files>,
    pub off_main: Arc<OffMain>,
    pub distros: Arc<WslDistros>,
    pub targets: Arc<CliTargets>,
    pub store: Arc<AgentProbeStore>,
    pub identities: Arc<CliIdentities>,
    pub clock: Arc<dyn Clock>,
    pub platform: Platform,
    pub environment: ReadEnvironment,
    pub look_up: ProgramLookup,
    pub program_wait: Duration,
    pub program_poll: Duration,
    first_live: Mutex<Option<FirstLiveDetectionListener>>,
    wait_before: Mutex<Option<WaitBeforeDetection>>,
}

impl DetectionServices {
    #[must_use]
    pub fn new(
        files: Arc<dyn Files>,
        off_main: Arc<OffMain>,
        distros: Arc<WslDistros>,
        targets: Arc<CliTargets>,
        clock: Arc<dyn Clock>,
        platform: Platform,
    ) -> Self {
        let environment: ReadEnvironment = Arc::new(process_environment);
        Self {
            store: Arc::new(AgentProbeStore::new(Arc::clone(&files), platform)),
            identities: Arc::new(CliIdentities::new(Arc::clone(&files))),
            look_up: look_up_on_path(Arc::clone(&files), Arc::clone(&environment), platform),
            files,
            off_main,
            distros,
            targets,
            clock,
            platform,
            environment,
            program_wait: PROGRAM_WAIT,
            program_poll: PROGRAM_POLL,
            first_live: Mutex::default(),
            wait_before: Mutex::default(),
        }
    }

    /// `setFirstLiveDetectionListener(listener)`
    pub fn set_first_live_detection_listener(&self, listener: Option<FirstLiveDetectionListener>) {
        *lock(&self.first_live) = listener;
    }

    /// Every detection waits for it. The original has its variables before anything can ask for one.
    pub fn set_wait_before_detection(&self, wait: Option<WaitBeforeDetection>) {
        *lock(&self.wait_before) = wait;
    }

    fn tell_first_live_detection(&self) {
        let listener = lock(&self.first_live).clone();
        if let Some(listener) = listener {
            listener();
        }
    }
}

/// An answer, with what the detector knows of it and does not tell.
struct Detected {
    info: Arc<AgentInfo>,
    /// The file it found, where it could be read.
    identity: Option<FileIdentity>,
    /// Whether the next caller gets it too.
    keep: bool,
}

impl Detected {
    /// The path of a CLI that was found.
    fn found_path(&self) -> Option<&str> {
        self.info.path.as_deref().filter(|_| self.info.found)
    }
}

type Answer = SharedAnswer<Arc<Detected>>;

/// What a look ahead brought.
#[derive(Debug, Clone, Default)]
struct Ahead {
    /// The CLI it found.
    found: Option<String>,
    /// Those that no earlier launch had asked. What the store says of them is no remembered answer.
    asked_first: Vec<String>,
}

/// Every map is by the path from Settings, or an empty text.
#[derive(Default)]
struct State {
    cached: IndexMap<String, Arc<Detected>>,
    inflight: HashMap<String, (u64, Answer)>,
    latest: Option<Arc<Detected>>,
    /// Counts the invalidations. A detection from before one keeps nothing.
    generation: u64,
    remembered: HashMap<String, Arc<Detected>>,
    remembered_inflight: HashMap<String, (u64, Answer)>,
    /// Paths whose CLI was replaced and not found since. A NOT FOUND is not kept for one.
    lost_to_replacement: HashSet<String>,
    /// Looks at the disk that run, each for an answer found before. The original looks without waiting, so
    /// whoever asks meanwhile waits for the look.
    looks: HashMap<String, (u64, SharedAnswer<()>)>,
    /// The look before anybody used the agent. The first detection takes what it found.
    ahead: HashMap<String, SharedAnswer<Ahead>>,
    /// Starts that wait for an update, with the answer from before it.
    update_waits: HashMap<String, (u64, Arc<Detected>, Answer)>,
    started: u64,
}

impl State {
    const fn next_id(&mut self) -> u64 {
        self.started += 1;
        self.started
    }

    fn holds(&self, key: &str, detected: &Arc<Detected>) -> bool {
        self.cached
            .get(key)
            .is_some_and(|cached| Arc::ptr_eq(cached, detected))
    }

    fn keep(&mut self, key: &str, detected: &Arc<Detected>) {
        self.cached.insert(key.to_owned(), Arc::clone(detected));
        self.latest = Some(Arc::clone(detected));
    }
}

/// `AgentDetector`
#[derive(Clone)]
pub struct AgentDetector {
    detector: Arc<Detector>,
}

struct Detector {
    config: AgentDetectorConfig,
    services: Arc<DetectionServices>,
    state: Mutex<State>,
    cli_replaced: Mutex<Option<CliReplacedListener>>,
}

impl AgentDetector {
    #[must_use]
    pub fn new(config: AgentDetectorConfig, services: Arc<DetectionServices>) -> Self {
        Self {
            detector: Arc::new(Detector {
                config,
                services,
                state: Mutex::default(),
                cli_replaced: Mutex::default(),
            }),
        }
    }

    /// `detect(overridePath, options)`. Callers at the same time share one detection, and one that nobody
    /// waits for any more still ends. Has to be called inside a tokio runtime.
    pub async fn detect(
        &self,
        override_path: Option<&str>,
        options: DetectOptions,
    ) -> Arc<AgentInfo> {
        let wait = lock(&self.detector.services.wait_before).clone();
        if let Some(wait) = wait {
            wait().await;
        }
        let key = override_path.unwrap_or_default();
        if options.ahead {
            self.detector.look_ahead(key).await;
            return Arc::default();
        }
        let detected = self.detector.detect(key, options.allow_remembered).await;
        Arc::clone(&detected.info)
    }

    /// `getCachedVersion(cliPath)`: of the CLI at the path, or else of the one found last.
    #[must_use]
    pub fn cached_version(&self, cli_path: Option<&str>) -> Option<String> {
        let state = lock(&self.detector.state);
        let at_path = cli_path.filter(|path| !path.is_empty()).and_then(|path| {
            let mut cached = state.cached.values();
            cached.find(|detected| detected.info.path.as_deref() == Some(path))
        });
        at_path.or(state.latest.as_ref())?.info.version.clone()
    }

    /// `getCachedPath()`
    #[must_use]
    pub fn cached_path(&self) -> Option<String> {
        let state = lock(&self.detector.state);
        state.latest.as_ref()?.found_path().map(str::to_owned)
    }

    /// `liveFoundPaths()`
    #[must_use]
    pub fn live_found_paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = Vec::new();
        for detected in lock(&self.detector.state).cached.values() {
            if let Some(path) = detected.found_path().filter(|path| !path.is_empty())
                && !paths.iter().any(|known| known == path)
            {
                paths.push(path.to_owned());
            }
        }
        paths
    }

    /// `onCliReplaced(listener)`
    pub fn on_cli_replaced(&self, listener: Option<CliReplacedListener>) {
        *lock(&self.detector.cli_replaced) = listener;
    }

    /// `invalidateCache()`. A detection that runs still answers its callers.
    pub fn invalidate_cache(&self) {
        let mut state = lock(&self.detector.state);
        *state = State {
            generation: state.generation + 1,
            started: state.started,
            ..State::default()
        };
    }
}

/// What a caller does next, decided under the lock.
enum Step {
    Give(Arc<Detected>),
    Wait(Answer),
    Detect,
    /// The file of a CLI that was found before is looked at first.
    Look(SharedAnswer<()>),
}

impl Detector {
    async fn detect(self: &Arc<Self>, key: &str, allow_remembered: bool) -> Arc<Detected> {
        let mut looked = false;
        loop {
            let step = {
                let mut state = lock(&self.state);
                let found = state.cached.get(key).cloned();
                let found = found
                    .filter(|found| !allow_remembered && !looked && self.may_be_replaced(found));
                match (state.update_waits.get(key), state.looks.get(key), found) {
                    (Some((_, found, _)), ..) if allow_remembered => Step::Give(Arc::clone(found)),
                    (Some((_, _, wait)), ..) => Step::Wait(wait.clone()),
                    (None, Some((_, look)), _) => Step::Look(look.clone()),
                    (None, None, Some(found)) => {
                        Step::Look(self.start_look(&mut state, key, found))
                    }
                    (None, None, None) => Step::Detect,
                }
            };
            match step {
                Step::Give(detected) => return detected,
                Step::Wait(answer) => return answer.await,
                Step::Detect => return self.detect_now(key, allow_remembered, false).await,
                Step::Look(look) => look.await,
            }
            looked = true;
        }
    }

    /// Looks whether a CLI is being replaced, and if so starts the wait for it.
    fn start_look(
        self: &Arc<Self>,
        state: &mut State,
        key: &str,
        found: Arc<Detected>,
    ) -> SharedAnswer<()> {
        let id = state.next_id();
        let (detector, own_key) = (Arc::clone(self), key.to_owned());
        let look = share(async move {
            let is_being_replaced = detector.is_being_replaced(&found).await;
            let mut state = lock(&detector.state);
            // An invalidation meanwhile forgot the look and the answer.
            if state
                .looks
                .get(&own_key)
                .is_some_and(|(running, _)| *running == id)
            {
                state.looks.remove(&own_key);
                if is_being_replaced && state.holds(&own_key, &found) {
                    detector.start_update_wait(&mut state, own_key, found);
                }
            }
        });
        state.looks.insert(key.to_owned(), (id, look.clone()));
        look
    }

    fn start_update_wait(self: &Arc<Self>, state: &mut State, key: String, found: Arc<Detected>) {
        let id = state.next_id();
        let (detector, own_key, before) = (Arc::clone(self), key.clone(), Arc::clone(&found));
        let wait = share(async move {
            let detected = detector.detect_through_update(&own_key, &before).await;
            let waits = &mut lock(&detector.state).update_waits;
            if waits
                .get(&own_key)
                .is_some_and(|(running, ..)| *running == id)
            {
                waits.remove(&own_key);
            }
            detected
        });
        state.update_waits.insert(key, (id, found, wait));
    }

    /// `detectThroughUpdate(overridePath, found)`
    async fn detect_through_update(
        self: &Arc<Self>,
        key: &str,
        found: &Arc<Detected>,
    ) -> Arc<Detected> {
        if let Some(path) = found.found_path().filter(|path| !path.is_empty())
            && !self.exists(path).await
        {
            let moved = self.detect_now(key, false, false).await;
            if moved.info.found {
                return moved;
            }
        }
        let is_whole = self.wait_for_whole_program(found).await;
        let replaced = {
            let mut state = lock(&self.state);
            let current = state.cached.get(key).cloned();
            let current = current.filter(|current| current.info.found);
            if current.is_none() {
                state.cached.shift_remove(key);
            }
            let never_came_back = !is_whole && state.holds(key, found);
            current.is_none() || never_came_back
        };
        self.detect_now(key, false, replaced).await
    }

    /// `detectNow(overridePath, options)`
    async fn detect_now(
        self: &Arc<Self>,
        key: &str,
        allow_remembered: bool,
        mut replaced: bool,
    ) -> Arc<Detected> {
        // Kept here too, because the listener it tells may invalidate the cache.
        let mut dropped = false;
        loop {
            let cached = lock(&self.state).cached.get(key).cloned();
            if let Some(cached) = cached {
                let is_gone = cached.found_path().is_some_and(|path| !path.is_empty())
                    && (replaced || self.has_changed(&cached).await);
                if !is_gone {
                    if lock(&self.state).holds(key, &cached) {
                        return cached;
                    }
                    // The cache was invalidated during the look at the disk, so this answer is an old one.
                    continue;
                }
                if self.drop_replaced(key, &cached) {
                    replaced = false;
                    dropped = true;
                }
                continue;
            }
            let answer = {
                let mut state = lock(&self.state);
                if state.cached.contains_key(key) {
                    continue;
                }
                let after_replacement =
                    dropped || replaced || state.lost_to_replacement.contains(key);
                if let Some((_, running)) = state.inflight.get(key) {
                    running.clone()
                } else if !after_replacement && allow_remembered && self.services.store.is_enabled()
                {
                    self.detect_remembered(&mut state, key)
                } else {
                    self.start_detection(&mut state, key, after_replacement)
                }
            };
            return answer.await;
        }
    }

    /// `dropIfReplacedOnDisk(key, result, replaced)`, for one that was. Whether this call dropped it. The
    /// next detection of the key then comes after a replacement.
    fn drop_replaced(&self, key: &str, detected: &Arc<Detected>) -> bool {
        {
            let mut state = lock(&self.state);
            if !state.holds(key, detected) {
                return false;
            }
            state.cached.shift_remove(key);
            state.lost_to_replacement.insert(key.to_owned());
            if state
                .latest
                .as_ref()
                .is_some_and(|latest| Arc::ptr_eq(latest, detected))
            {
                state.latest = None;
            }
        }
        let path = detected.found_path().unwrap_or_default();
        tracing::warn!(
            "[agent-detect] {}: {path} ({}) changed on disk since detection found it; detecting again.",
            self.config.binary_name,
            detected.info.version.as_deref().unwrap_or("no version"),
        );
        let listener = lock(&self.cli_replaced).clone();
        if let Some(listener) = listener {
            listener(path);
        }
        true
    }

    /// Asks the CLI before anybody uses the agent. What it says goes to the store with the files it came from, and
    /// the first detection takes it from there when they are still the same files. Nobody hears that an agent is in use.
    async fn look_ahead(self: &Arc<Self>, key: &str) {
        // Without the store there is no place for the answer. A look into a distro would start it.
        if !self.services.store.is_enabled()
            || parse_wsl_cli_path(Some(key), self.services.platform).is_some()
        {
            return;
        }
        let looking = {
            let mut state = lock(&self.state);
            if state.cached.contains_key(key)
                || state.inflight.contains_key(key)
                || state.ahead.contains_key(key)
            {
                return;
            }
            let (detector, own_key) = (Arc::clone(self), key.to_owned());
            let looking = share(async move {
                let mut walk = Walk {
                    asked_first: Some(Vec::new()),
                    ..Walk::default()
                };
                let detected = detector.perform_detection(&own_key, &mut walk).await;
                let found = detected.found_path().filter(|_| detected.info.found);
                Ahead {
                    found: found.map(str::to_owned),
                    asked_first: walk.asked_first.unwrap_or_default(),
                }
            });
            state.ahead.insert(key.to_owned(), looking.clone());
            looking
        };
        looking.await;
    }

    fn start_detection(
        self: &Arc<Self>,
        state: &mut State,
        key: &str,
        after_replacement: bool,
    ) -> Answer {
        let (id, generation) = (state.next_id(), state.generation);
        let (detector, own_key) = (Arc::clone(self), key.to_owned());
        let ahead = state.ahead.remove(key).filter(|_| !after_replacement);
        let answer = share(async move {
            // Only the CLI that it found. All else may answer in another way by now, and is asked.
            let found = match ahead {
                Some(looking) => looking.await.found,
                None => None,
            };
            let mut walk = Walk {
                of_this_launch: found.into_iter().collect(),
                after_replacement,
                ..Walk::default()
            };
            let detected = detector.perform_detection(&own_key, &mut walk).await;
            let was_remembered = {
                let mut state = lock(&detector.state);
                let is_current = generation == state.generation;
                if is_current && after_replacement {
                    if detected.info.found {
                        state.lost_to_replacement.remove(&own_key);
                    } else {
                        state.lost_to_replacement.insert(own_key.clone());
                    }
                }
                let is_kept = is_current && detected.keep;
                if is_kept {
                    state.keep(&own_key, &detected);
                }
                let inflight = &mut state.inflight;
                if inflight
                    .get(&own_key)
                    .is_some_and(|(running, _)| *running == id)
                {
                    inflight.remove(&own_key);
                }
                is_kept && state.remembered.remove(&own_key).is_some()
            };
            if was_remembered {
                detector.services.tell_first_live_detection();
            }
            detected
        });
        state.inflight.insert(key.to_owned(), (id, answer.clone()));
        answer
    }

    /// `detectRemembered(key, overridePath)`
    fn detect_remembered(self: &Arc<Self>, state: &mut State, key: &str) -> Answer {
        if let Some(remembered) = state.remembered.get(key) {
            return std::future::ready(Arc::clone(remembered)).boxed().shared();
        }
        if let Some((_, running)) = state.remembered_inflight.get(key) {
            return running.clone();
        }
        let (id, generation) = (state.next_id(), state.generation);
        let (detector, own_key) = (Arc::clone(self), key.to_owned());
        // A list waits for no look ahead that still runs.
        let looked = state.ahead.get(key).and_then(|looking| looking.peek());
        let of_this_launch = looked.map_or_else(Vec::new, |ahead| ahead.asked_first.clone());
        let answer = share(async move {
            let mut walk = Walk {
                allow_remembered: true,
                of_this_launch,
                ..Walk::default()
            };
            let detected = detector.perform_detection(&own_key, &mut walk).await;
            let mut state = lock(&detector.state);
            let is_current = generation == state.generation && detected.keep;
            let running = &mut state.remembered_inflight;
            if running
                .get(&own_key)
                .is_some_and(|(running, _)| *running == id)
            {
                running.remove(&own_key);
            }
            if let Some(live) = state.cached.get(&own_key) {
                return Arc::clone(live);
            }
            if !walk.used_memory {
                if is_current {
                    state.keep(&own_key, &detected);
                }
                return detected;
            }
            let marked = Arc::new(Detected {
                info: Arc::new(AgentInfo {
                    remembered: true,
                    ..(*detected.info).clone()
                }),
                identity: None,
                keep: true,
            });
            if is_current {
                state.remembered.insert(own_key, Arc::clone(&marked));
            }
            marked
        });
        state
            .remembered_inflight
            .insert(key.to_owned(), (id, answer.clone()));
        answer
    }

    async fn exists(&self, path: &str) -> bool {
        let (files, path) = (Arc::clone(&self.services.files), path.to_owned());
        blocking(move || files.exists(&path)).await
    }

    /// What `isBeingReplaced` knows without a look at the disk.
    fn may_be_replaced(&self, detected: &Detected) -> bool {
        self.services.platform.is_windows()
            && detected.identity.is_some()
            && detected.found_path().is_some_and(|path| !path.is_empty())
    }

    /// `isBeingReplaced(result)`: whether its program is gone or half written. Only Windows shows that, where
    /// an update cannot swap a file that runs.
    async fn is_being_replaced(&self, detected: &Detected) -> bool {
        let platform = self.services.platform;
        let Some(path) = detected
            .found_path()
            .filter(|_| self.may_be_replaced(detected))
        else {
            return false;
        };
        let (files, path) = (Arc::clone(&self.services.files), path.to_owned());
        blocking(move || !NpmShims::new(&*files, platform).is_windows_cli_program_whole(&path))
            .await
    }

    /// `waitForWholeProgram(result)`: whether it was in time.
    async fn wait_for_whole_program(&self, detected: &Detected) -> bool {
        let started_at = Instant::now();
        let (name, path) = (
            &self.config.binary_name,
            detected.found_path().unwrap_or_default(),
        );
        let wait = self.services.program_wait;
        tracing::warn!("[agent-detect] {name}: {path} is being replaced on disk; waiting for it.");
        while started_at.elapsed() < wait {
            tokio::time::sleep(self.services.program_poll).await;
            if self.is_being_replaced(detected).await {
                continue;
            }
            let waited = started_at.elapsed().as_millis();
            tracing::info!("[agent-detect] {name}: {path} is whole again after {waited} ms");
            return true;
        }
        let wait = wait.as_millis();
        tracing::warn!(
            "[agent-detect] {name}: {path} was still not a whole program after {wait} ms"
        );
        false
    }

    /// Whether another file is where the CLI was found.
    async fn has_changed(&self, detected: &Detected) -> bool {
        // An answer from a WSL distro has no identity, and its file is not looked at.
        let (Some(path), Some(identity)) = (detected.found_path(), detected.identity.clone())
        else {
            return false;
        };
        let (identities, path) = (Arc::clone(&self.services.identities), path.to_owned());
        let compared = blocking(move || identities.compare(&path, Some(&identity))).await;
        compared == CliIdentitySinceDetection::Changed
    }
}

#[cfg(test)]
mod tests;
