//! Speech to text as the app sees it: a press starts a session, sends it sound and gets its text.
//!
//! The engine runs in the worker. This keeps the sessions, gets the models, and warms the engine the
//! settings name, so that the first press shows text at once.

mod models;
mod report;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_types::{
    DictationConfig, DictationEngineTier, DictationHardwareProfile, DictationInfo,
    DictationModelProgress, DictationStartOptions, DictationStartResult,
};
use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::time::timeout;

pub use models::ModelDownloadError;
pub use report::{FailureReport, ServiceReports, Tags, held_for_bucket, late_by_bucket};

use crate::client::{ClientEvent, DictationClient, DictationError, FinalizeError};
use crate::hardware::{HardwareDetector, select_tier};
use crate::info::{build_dictation_info, primary_model};
use crate::locks::lock;
use crate::messages::EnsureEngine;
use crate::models::ModelStore;
use crate::owners::DictationSessions;
use crate::selection::{compute_engine_key, final_needs_sentence_case, select_engine};
use models::ModelWork;
use report::EngineFacts;

/// How long a finalize waits for the last frames. A frame that got lost must not hold up the text.
const FRAME_LIMIT: Duration = Duration::from_millis(500);

pub struct ServiceParts {
    /// The service takes its events.
    pub client: DictationClient,
    pub models: ModelStore,
    pub hardware: HardwareDetector,
    pub reports: Arc<dyn ServiceReports>,
}

/// What the service tells the windows.
#[derive(Debug, Clone, PartialEq)]
pub enum ServiceEvent {
    /// The text so far, which a later one may revise.
    Partial {
        dictation_session_id: String,
        text: String,
    },
    /// The text to keep.
    Final {
        dictation_session_id: String,
        text: String,
    },
    ModelProgress(DictationModelProgress),
}

type Listener = Box<dyn Fn(ServiceEvent) + Send + Sync>;

/// Why a session did not start, in words the user reads.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct StartError(String);

/// Why a press ended with no text.
#[derive(Debug, thiserror::Error)]
pub enum StopError {
    /// The worker took too long, and it had shown no text to keep.
    #[error(transparent)]
    Refused(#[from] RefusalError),
    #[error(transparent)]
    Failed(#[from] DictationError),
}

/// Why an engine was not made ready.
#[derive(Debug, thiserror::Error)]
enum PrepareFailure {
    #[error(transparent)]
    Download(#[from] ModelDownloadError),
    #[error(transparent)]
    Engine(#[from] DictationError),
}

struct ActiveSession {
    /// How many frames it got.
    frames: watch::Sender<u64>,
    /// The text the user is looking at.
    last_partial: Mutex<String>,
    facts: EngineFacts,
}

#[derive(Default)]
struct State {
    /// In the order they started.
    active: IndexMap<String, Arc<ActiveSession>>,
    counter: u64,
    /// The settings of the last warm. `None` while dictation is off, so nothing starts a worker by itself.
    warm_config: Option<DictationConfig>,
    /// Goes up with each warm, and when dictation is turned off. A warm that is no longer the last one
    /// stops before the worker, and its failure is nobody's.
    warm_generation: u64,
    models: ModelWork,
    /// Events wait here, so they go out in order and with no lock held.
    events: VecDeque<ServiceEvent>,
    is_delivering: bool,
}

impl State {
    fn begin_warm(&mut self, config: Option<DictationConfig>) -> u64 {
        self.warm_config = config;
        self.warm_generation += 1;
        self.warm_generation
    }

    /// Begins a warm with the settings of the last one. `None` while dictation is off.
    fn warm_again(&mut self) -> Option<(DictationConfig, u64)> {
        let config = self.warm_config.clone()?;
        let generation = self.begin_warm(Some(config.clone()));
        Some((config, generation))
    }
}

struct Inner {
    client: DictationClient,
    models: ModelStore,
    hardware: HardwareDetector,
    reports: Arc<dyn ServiceReports>,
    runtime: Handle,
    listener: OnceLock<Listener>,
    state: Mutex<State>,
    /// How many events went out.
    delivered: watch::Sender<u64>,
}

/// Clones share the service. Await a call to its end, as with [`DictationClient`].
#[derive(Clone)]
pub struct TranscriptionService(Arc<Inner>);

impl TranscriptionService {
    /// Call it inside the app's runtime. The other calls may come from any thread.
    pub fn new(parts: ServiceParts) -> Self {
        let service = Self(Arc::new(Inner {
            client: parts.client,
            models: parts.models,
            hardware: parts.hardware,
            reports: parts.reports,
            runtime: Handle::current(),
            listener: OnceLock::new(),
            state: Mutex::default(),
            delivered: watch::Sender::new(0),
        }));
        let inner = Arc::downgrade(&service.0);
        service
            .0
            .client
            .listen(move |event| on_client_event(&inner, event));
        service
    }

    /// Sets who hears of events. Only the first listener counts. It is called with no lock held.
    pub fn listen(&self, listener: impl Fn(ServiceEvent) + Send + Sync + 'static) {
        let _ = self.0.listener.set(Box::new(listener));
    }

    /// Starts a session. A warm engine makes it instant. It downloads a missing model first.
    pub async fn start(
        &self,
        options: DictationStartOptions,
    ) -> Result<DictationStartResult, StartError> {
        let config = config_of(options);
        let profile = self.0.hardware.detect().await;
        let selected = select_engine(&profile, &config);
        let engine_key = compute_engine_key(&selected, &config);
        let is_remote = selected.is_remote;
        let prepared = self
            .prepare(&selected, &engine_key)
            .await
            .map_err(|failure| self.prepare_failed(&failure, is_remote))?;

        let session = Arc::new(ActiveSession {
            frames: watch::channel(0).0,
            last_partial: Mutex::default(),
            facts: (&selected).into(),
        });
        let (engine_id, model_id) = (selected.id, primary_model(&selected.models));
        let sentence_case_final = final_needs_sentence_case(&selected);
        let engine = EnsureEngine {
            engine_key,
            selection: selected,
            models: prepared.resolved,
            remote: config.remote,
            warm_cap: warm_cap(&profile),
        };
        let (dictation_session_id, created) = {
            let mut state = self.0.lock();
            state.counter += 1;
            let dictation_session_id = format!("dictation-{}", state.counter);
            state.active.insert(dictation_session_id.clone(), session);
            // Sent under the lock, so turning dictation off comes before it or ends it.
            let created = self.0.client.create_session(&dictation_session_id, engine);
            (dictation_session_id, created)
        };
        if let Err(error) = created.await {
            self.0.lock().active.shift_remove(&dictation_session_id);
            // The worker may still be creating the session, and then nobody would end it.
            self.0.client.cancel(&dictation_session_id);
            return Err(self.prepare_failed(&error.into(), is_remote));
        }
        Ok(DictationStartResult {
            dictation_session_id,
            engine_id,
            model_id: model_id.map(|model| model.id.to_owned()),
            needs_download: prepared.needs_download,
            sentence_case_final,
        })
    }

    /// Loads the live engine these settings name, for the next press. It never fails: a failed download
    /// shows on the bar, and anything else is logged. `None` means dictation was turned off, and ends
    /// the worker. What is asked for counts from the call on, and the rest happens as it is awaited.
    pub fn prewarm(
        &self,
        config: Option<DictationConfig>,
    ) -> impl Future<Output = ()> + Send + use<> {
        let generation = self.0.lock().begin_warm(config.clone());
        if config.is_none() {
            self.cancel_all();
            self.0.client.release();
        }
        let service = self.clone();
        async move {
            if let Some(config) = config {
                service.warm(config, generation, false).await;
            }
        }
    }

    /// `is_silent` is for a warm nobody asked for. Its failure does not show.
    async fn warm(&self, config: DictationConfig, generation: u64, is_silent: bool) {
        let profile = self.0.hardware.detect().await;
        let selected = select_engine(&profile, &config);
        let engine_key = compute_engine_key(&selected, &config);
        let is_remote = selected.is_remote;
        let warmed = match self.prepare(&selected, &engine_key).await {
            Err(failure) => Err(failure),
            Ok(prepared) => {
                let engine = EnsureEngine {
                    engine_key,
                    selection: selected,
                    models: prepared.resolved,
                    remote: config.remote,
                    warm_cap: warm_cap(&profile),
                };
                let request = {
                    let state = self.0.lock();
                    if state.warm_generation != generation {
                        return;
                    }
                    // Sent under the lock, so turning dictation off comes before it or ends it.
                    self.0.client.ensure_warm(engine)
                };
                request.await.map_err(Into::into)
            }
        };
        let Err(failure) = warmed else { return };
        if self.0.lock().warm_generation != generation {
            return;
        }
        tracing::warn!("[transcription] dictation warm failed: {failure}");
        if !is_silent {
            self.prepare_failed(&failure, is_remote);
        }
    }

    /// Shows and reports a failure to make an engine ready, and gives the error for the caller. Only a
    /// download shows on the bar: a worker that failed has a model that is fine.
    fn prepare_failed(&self, failure: &PrepareFailure, is_remote: bool) -> StartError {
        match failure {
            PrepareFailure::Download(failure) => {
                self.show_download_failure(failure);
                report::report_download(&*self.0.reports, failure);
            }
            PrepareFailure::Engine(error) => {
                report::report_engine(&*self.0.reports, error, is_remote)
            }
        }
        StartError(failure.to_string())
    }

    /// Takes one frame of 16 kHz mono sound. One for a session that ended is dropped.
    pub fn ingest(&self, dictation_session_id: &str, pcm: Vec<i16>) {
        let Some(session) = self.0.session(dictation_session_id) else {
            return;
        };
        self.0.client.push(dictation_session_id, pcm);
        session.frames.send_modify(|count| *count += 1);
    }

    /// Ends a session and gives its text, which is empty for a session that is not there.
    ///
    /// Frames and this call come over different channels, so the last frames can still be under way.
    /// `expected_frames` is how many the window sent, and this waits a moment for them.
    pub async fn finalize(
        &self,
        dictation_session_id: &str,
        expected_frames: Option<u64>,
    ) -> Result<String, StopError> {
        let Some(session) = self.0.session(dictation_session_id) else {
            return Ok(String::new());
        };
        if let Some(expected) = expected_frames.filter(|expected| *expected > 0) {
            let mut frames = session.frames.subscribe();
            // After the limit it writes down what has come.
            let _ = timeout(FRAME_LIMIT, frames.wait_for(|count| *count >= expected)).await;
            if !self.is_active(dictation_session_id) {
                return Ok(String::new());
            }
        }
        let text = match self.0.client.finalize(dictation_session_id).await {
            Ok(text) => Ok(text),
            Err(FinalizeError::Failed(error)) => {
                self.0.client.cancel(dictation_session_id);
                Err(error.into())
            }
            Err(FinalizeError::Late(late)) => {
                // No cancel: the worker may still be at it, and the client ends the session if nothing
                // comes. The words the user watched are kept instead of lost.
                let partial = lock(&session.last_partial).clone();
                let has_partial = !kangentic_shared_domain::js::trim(&partial).is_empty();
                let frame_count = *session.frames.borrow();
                let (service, facts) = (self.clone(), session.facts);
                self.0.runtime.spawn(async move {
                    if let Some(late) = late.outcome().await {
                        let reports = &*service.0.reports;
                        report::report_late_finalize(
                            reports,
                            late,
                            facts,
                            frame_count,
                            has_partial,
                        );
                    }
                });
                if has_partial {
                    Ok(partial)
                } else {
                    let error = DictationError::TimedOut;
                    Err(RefusalError::with_cause(error.to_string(), error).into())
                }
            }
        };
        let last_event = {
            let mut state = self.0.lock();
            state.active.shift_remove(dictation_session_id);
            if let Ok(text) = &text {
                state.events.push_back(ServiceEvent::Final {
                    dictation_session_id: dictation_session_id.to_owned(),
                    text: text.clone(),
                });
            }
            let under_way = state.events.len() + usize::from(state.is_delivering);
            *self.0.delivered.borrow() + under_way as u64
        };
        // The caller forgets the session's window once it has the answer, so the event goes first.
        self.0.deliver_up_to(last_event).await;
        if text.is_ok() {
            self.0.reports.dictation_used();
        }
        text
    }

    /// Whether the session is recording or finalizing.
    pub fn is_active(&self, dictation_session_id: &str) -> bool {
        self.0.lock().active.contains_key(dictation_session_id)
    }

    /// Drops a session without a text.
    pub fn cancel(&self, dictation_session_id: &str) {
        if self
            .0
            .lock()
            .active
            .shift_remove(dictation_session_id)
            .is_some()
        {
            self.0.client.cancel(dictation_session_id);
        }
    }

    fn cancel_all(&self) {
        let active = std::mem::take(&mut self.0.lock().active);
        for dictation_session_id in active.keys() {
            self.0.client.cancel(dictation_session_id);
        }
    }

    /// What the settings show: this computer, its engines and its models.
    pub async fn info(&self, config: &DictationConfig) -> DictationInfo {
        let profile = self.0.hardware.detect().await;
        let installed = self.0.models.installed().await.unwrap_or_default();
        let client = &self.0.client;
        build_dictation_info(
            profile,
            config,
            installed,
            client.is_given_up(),
            client.crash_reason(),
        )
    }

    /// Ends every session and the worker, because the app quits. It waits for nothing.
    pub fn dispose(&self) {
        self.0.lock().begin_warm(None);
        self.cancel_all();
        self.0.client.dispose();
    }
}

impl DictationSessions for TranscriptionService {
    fn is_active(&self, dictation_session_id: &str) -> bool {
        self.is_active(dictation_session_id)
    }

    fn cancel(&self, dictation_session_id: &str) {
        self.cancel(dictation_session_id);
    }
}

fn on_client_event(inner: &Weak<Inner>, event: ClientEvent) {
    let Some(inner) = inner.upgrade() else { return };
    match event {
        ClientEvent::Partial {
            dictation_session_id,
            text,
        } => {
            {
                let mut state = inner.lock();
                let Some(session) = state.active.get(&dictation_session_id) else {
                    return;
                };
                lock(&session.last_partial).clone_from(&text);
                state.events.push_back(ServiceEvent::Partial {
                    dictation_session_id,
                    text,
                });
            }
            inner.deliver();
        }
        // An idle worker was let go of. This puts the small one back, and shows no failure: the last
        // press was half an hour ago, and the next one reports its own.
        ClientEvent::Recycled { .. } => {
            let warm = inner.lock().warm_again();
            if let Some((config, generation)) = warm {
                let service = TranscriptionService(Arc::clone(&inner));
                inner
                    .runtime
                    .spawn(async move { service.warm(config, generation, true).await });
            }
        }
        ClientEvent::ModelLoadFailed { model_id } => {
            TranscriptionService(inner).replace_model(&model_id)
        }
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    fn session(&self, dictation_session_id: &str) -> Option<Arc<ActiveSession>> {
        self.lock().active.get(dictation_session_id).cloned()
    }

    /// Sends the events that wait. When another thread is at it, that one sends these too.
    fn deliver(&self) {
        loop {
            let event = {
                let mut state = self.lock();
                if state.is_delivering {
                    return;
                }
                let Some(event) = state.events.pop_front() else {
                    return;
                };
                state.is_delivering = true;
                event
            };
            let _delivering = Delivering(self);
            if let Some(listener) = self.listener.get() {
                listener(event);
            }
        }
    }

    /// Sends the events that wait, and returns once `count` have gone out in the service's life.
    async fn deliver_up_to(&self, count: u64) {
        let mut delivered = self.delivered.subscribe();
        loop {
            self.deliver();
            if *delivered.borrow_and_update() >= count || delivered.changed().await.is_err() {
                return;
            }
        }
    }
}

/// One event is with the listener until this is dropped, a listener that panics included.
struct Delivering<'inner>(&'inner Inner);

impl Drop for Delivering<'_> {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.is_delivering = false;
        self.0.delivered.send_modify(|count| *count += 1);
    }
}

/// Kept from the original: a press never passes on the settings of a remote engine.
fn config_of(options: DictationStartOptions) -> DictationConfig {
    DictationConfig {
        enabled: Some(true),
        engine_mode: Some(options.engine_mode),
        mode: options.mode,
        model_id: Some(options.model_id.flatten()),
        live_model_id: Some(options.live_model_id.flatten()),
        language: Some(options.language),
        ..DictationConfig::default()
    }
}

/// How many engines stay loaded. Two make a switch back instant, and a weak computer holds one.
fn warm_cap(profile: &DictationHardwareProfile) -> usize {
    if select_tier(profile) == DictationEngineTier::StreamingTiny {
        1
    } else {
        2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the original's `warmCap`: a weak computer keeps one engine loaded.
    #[test]
    fn a_weak_computer_keeps_one_engine_and_others_keep_two() {
        let computer = |cores: u32| {
            let profile = serde_json::json!({
                "cpuModel": "", "cpuCores": cores, "totalRamGb": 16, "hasAvx2": false,
                "gpu": "none", "platform": "linux", "arch": "x64"
            });
            serde_json::from_value(profile).unwrap()
        };
        assert_eq!(warm_cap(&computer(2)), 1);
        assert_eq!(warm_cap(&computer(8)), 2);
    }
}
