//! Two engines as one: a live one that shows text while the user speaks, and a final one that
//! writes the text to keep.
//!
//! `load` loads the live one only. The final one starts to load at the first press, while the user
//! speaks, so a worker that only waits holds the small model.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_shared_domain::js;
use kangentic_shared_types::{DictationEngineId, DictationEngineInfo};
use tokio::sync::watch;

use super::{
    BoxFuture, EngineError, EngineSession, FinalizeStep, ResolvedModel, SessionOptions, TranscriptionEngine,
    lock,
};
use crate::selection::engine_info;

/// How long a release waits for the final model before it keeps the live text. It leaves room for
/// the decode inside the app's 30 s limit on a finalize.
const FINAL_LOAD_WAIT: Duration = Duration::from_secs(15);

/// One of the two engines, and the id of the model it loads. The cloud loads none.
#[derive(Clone)]
pub struct HybridSlot {
    pub engine: Arc<dyn TranscriptionEngine>,
    pub model_id: Option<String>,
}

impl HybridSlot {
    fn models(&self, models: &[ResolvedModel]) -> Vec<ResolvedModel> {
        models
            .iter()
            .filter(|model| Some(&model.id) == self.model_id.as_ref())
            .cloned()
            .collect()
    }
}

/// Called with the id of a model whose files the library refused.
pub type OnModelLoadFailed = Arc<dyn Fn(&str) + Send + Sync>;

/// How the final engine's load ended, or `None` while it runs.
type LoadOutcome = Option<Result<(), EngineError>>;

#[derive(Default)]
struct FinalLoad {
    /// What `load` was given.
    models: Option<Vec<ResolvedModel>>,
    /// The load that runs or worked. One that failed is cleared, so the next press tries again.
    load: Option<watch::Receiver<LoadOutcome>>,
    /// Why the last load failed.
    error: Option<EngineError>,
}

pub struct HybridEngine {
    live: Option<HybridSlot>,
    refine: Option<HybridSlot>,
    final_load: Arc<Mutex<FinalLoad>>,
    on_model_load_failed: OnModelLoadFailed,
}

impl HybridEngine {
    /// At least one of the two engines has to be there.
    pub fn new(
        live: Option<HybridSlot>,
        refine: Option<HybridSlot>,
        on_model_load_failed: OnModelLoadFailed,
    ) -> Result<Self, EngineError> {
        if live.is_none() && refine.is_none() {
            return Err(EngineError::NoSlots);
        }
        Ok(Self {
            live,
            refine,
            final_load: Arc::default(),
            on_model_load_failed,
        })
    }

    /// Starts the final engine's load, unless one runs or worked.
    fn ensure_final_loading(&self, refine: &HybridSlot) {
        let mut state = lock(&self.final_load);
        if state.load.is_some() {
            return;
        }
        let Some(models) = &state.models else { return };
        let load = refine.engine.load(refine.models(models));
        let (outcome, receiver) = watch::channel(None);
        state.error = None;
        state.load = Some(receiver);
        drop(state);

        let final_load = Arc::clone(&self.final_load);
        let on_model_load_failed = Arc::clone(&self.on_model_load_failed);
        tokio::spawn(async move {
            let result = load.await;
            if let Err(error) = &result {
                {
                    let mut state = lock(&final_load);
                    state.load = None;
                    state.error = Some(error.clone());
                }
                report_load_failure(&on_model_load_failed, error);
            }
            outcome.send_replace(Some(result));
        });
    }
}

fn report_load_failure(on_model_load_failed: &OnModelLoadFailed, error: &EngineError) {
    if let EngineError::ModelLoad { model_id, .. } = error {
        on_model_load_failed(model_id);
    }
}

/// Waits for the load the press started. It never starts one: when that load has already failed,
/// this says so at once and the next press tries again.
async fn final_ready(final_load: &Mutex<FinalLoad>) -> Result<(), EngineError> {
    let mut load = {
        let state = lock(final_load);
        match &state.load {
            Some(load) => load.clone(),
            None => return Err(state.error.clone().unwrap_or(EngineError::FinalNotStarted)),
        }
    };
    let outcome = load.wait_for(Option::is_some).await;
    match outcome.as_deref() {
        Ok(Some(result)) => result.clone(),
        _ => Err(EngineError::FinalNotStarted),
    }
}

impl TranscriptionEngine for HybridEngine {
    fn info(&self) -> DictationEngineInfo {
        engine_info(DictationEngineId::Hybrid)
    }

    fn load(&self, models: Vec<ResolvedModel>) -> BoxFuture<Result<(), EngineError>> {
        let live_load = self
            .live
            .as_ref()
            .map(|live| live.engine.load(live.models(&models)));
        lock(&self.final_load).models = Some(models);
        let on_model_load_failed = Arc::clone(&self.on_model_load_failed);
        Box::pin(async move {
            let Some(live_load) = live_load else { return Ok(()) };
            live_load
                .await
                .inspect_err(|error| report_load_failure(&on_model_load_failed, error))
        })
    }

    fn create_session(&self, options: SessionOptions) -> Result<Arc<dyn EngineSession>, EngineError> {
        let last_live_partial = Arc::new(Mutex::new(String::new()));
        let live = match &self.live {
            Some(live) => {
                let last_live_partial = Arc::clone(&last_live_partial);
                let on_partial = Arc::clone(&options.on_partial);
                Some(live.engine.create_session(SessionOptions {
                    on_partial: Arc::new(move |text| {
                        lock(&last_live_partial).clone_from(&text);
                        on_partial(text);
                    }),
                    ..options.clone()
                })?)
            }
            None => None,
        };
        if let Some(refine) = &self.refine {
            self.ensure_final_loading(refine);
        }
        Ok(Arc::new(HybridSession(Arc::new(Session {
            live,
            refine: self.refine.clone(),
            final_load: Arc::clone(&self.final_load),
            options,
            last_live_partial,
            sound: Mutex::default(),
        }))))
    }

    fn dispose(&self) -> BoxFuture<()> {
        let final_load = Arc::clone(&self.final_load);
        let engines: Vec<_> = [&self.live, &self.refine]
            .into_iter()
            .flatten()
            .map(|slot| Arc::clone(&slot.engine))
            .collect();
        Box::pin(async move {
            // A load that still runs would hand its model to an engine that has let go.
            let has_load = lock(&final_load).load.is_some();
            if has_load {
                let _ = final_ready(&final_load).await;
            }
            for engine in engines {
                engine.dispose().await;
            }
        })
    }
}

/// The sound of the utterance, and the session that decodes it at the end.
#[derive(Default)]
struct Sound {
    frames: Vec<Vec<i16>>,
    final_session: Option<Arc<dyn EngineSession>>,
}

struct Session {
    live: Option<Arc<dyn EngineSession>>,
    refine: Option<HybridSlot>,
    final_load: Arc<Mutex<FinalLoad>>,
    options: SessionOptions,
    /// The last text the live engine showed.
    last_live_partial: Arc<Mutex<String>>,
    sound: Mutex<Sound>,
}

impl Session {
    /// Ends on the live text, from a full decode. If that fails too, on the last text shown.
    async fn live_fallback(&self) -> Result<String, EngineError> {
        let Some(live) = &self.live else {
            return Ok(String::new());
        };
        (self.options.on_finalize_step)(FinalizeStep::LiveFallback);
        let text = live.finalize().await;
        Ok(text.unwrap_or_else(|_| lock(&self.last_live_partial).clone()))
    }

    /// Makes the final session and gives it all the sound.
    fn start_final(&self, refine: &HybridSlot) -> Result<Arc<dyn EngineSession>, EngineError> {
        let session = refine.engine.create_session(SessionOptions {
            on_partial: Arc::new(|_| {}),
            ..self.options.clone()
        })?;
        let mut sound = lock(&self.sound);
        for frame in std::mem::take(&mut sound.frames) {
            session.push(&frame);
        }
        sound.final_session = Some(Arc::clone(&session));
        Ok(session)
    }

    async fn finalize(&self) -> Result<String, EngineError> {
        let Some(refine) = &self.refine else {
            return self.live_fallback().await;
        };
        (self.options.on_finalize_step)(FinalizeStep::FinalLoadWait);
        let ready = final_ready(&self.final_load);
        if self.live.is_some() {
            if !matches!(tokio::time::timeout(FINAL_LOAD_WAIT, ready).await, Ok(Ok(()))) {
                return self.live_fallback().await;
            }
        } else {
            // There is no live text to keep, so a load that failed is the answer.
            ready.await?;
        }

        // Made before the live session is cancelled. A cancelled live session has no sound left to
        // fall back on.
        let final_session = match self.start_final(refine) {
            Ok(session) => session,
            Err(error) if self.live.is_none() => return Err(error),
            Err(_) => return self.live_fallback().await,
        };
        if let Some(live) = &self.live {
            live.cancel();
        }
        (self.options.on_finalize_step)(FinalizeStep::FinalDecode);
        final_session.finalize().await.or_else(|error| {
            let shown = lock(&self.last_live_partial).clone();
            if js::trim(&shown).is_empty() {
                Err(error)
            } else {
                Ok(shown)
            }
        })
    }
}

struct HybridSession(Arc<Session>);

impl EngineSession for HybridSession {
    fn push(&self, pcm: &[i16]) {
        if let Some(live) = &self.0.live {
            live.push(pcm);
        }
        if self.0.refine.is_some() {
            lock(&self.0.sound).frames.push(pcm.to_vec());
        }
    }

    fn finalize(&self) -> BoxFuture<Result<String, EngineError>> {
        let session = Arc::clone(&self.0);
        Box::pin(async move { session.finalize().await })
    }

    fn cancel(&self) {
        if let Some(live) = &self.0.live {
            live.cancel();
        }
        let final_session = {
            let mut sound = lock(&self.0.sound);
            sound.frames.clear();
            sound.final_session.clone()
        };
        if let Some(session) = final_session {
            session.cancel();
        }
    }

    fn drain(&self) -> BoxFuture<()> {
        let final_session = lock(&self.0.sound).final_session.clone();
        let drains: Vec<_> = [self.0.live.clone(), final_session]
            .into_iter()
            .flatten()
            .map(|session| session.drain())
            .collect();
        Box::pin(async move {
            for drain in drains {
                drain.await;
            }
        })
    }
}
