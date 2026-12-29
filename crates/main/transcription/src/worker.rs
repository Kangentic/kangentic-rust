//! The dictation worker: a process of its own that holds the engines.
//!
//! A fault inside the speech library ends this process and nothing else. The app starts it again.

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::engines::{
    BoxFuture, EngineError, EngineParts, EngineSession, SessionOptions, TranscriptionEngine,
    build_engine,
};
use crate::locks::lock;
use crate::messages::{EnsureEngine, WorkerReply, WorkerRequest};

/// Nothing else ends a session whose finalize got lost, and one that stays open keeps its engine.
/// It is far longer than anyone holds the key.
const SESSION_LIMIT: Duration = Duration::from_secs(10 * 60);

type Engine = Arc<dyn TranscriptionEngine>;
pub type Post = Arc<dyn Fn(WorkerReply) + Send + Sync>;
/// Makes the engine of a request. The second argument hears of a model whose files were refused.
pub type BuildEngine = Box<
    dyn Fn(&EnsureEngine, Arc<dyn Fn(&str) + Send + Sync>) -> Result<Engine, EngineError> + Send,
>;

/// Runs the worker on this process's own input and output. It ends the process.
///
/// Call it from `block_on` of a runtime with one thread. As in the original, a streaming engine decodes on that
/// thread, so a watchdog of the runtime sees when a decode holds it. Every other decode has a thread of its own.
/// Nothing else may write to the process's output.
pub async fn run_worker(parts: EngineParts) -> Infallible {
    let (requests, received) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            match serde_json::from_str(&line) {
                // At once, even while a decode holds the other thread. Where no agent may start, nothing else ends this
                // process. That is so outside the test container and a preview.
                Ok(WorkerRequest::Shutdown) => break,
                Ok(request) => {
                    if requests.send(request).is_err() {
                        break;
                    }
                }
                // A line this worker cannot read is dropped, as in the original.
                Err(_) => {}
            }
        }
        // The app said so, or is gone.
        std::process::exit(0)
    });
    let post: Post = Arc::new(|reply| {
        if let Ok(mut line) = serde_json::to_vec(&reply) {
            line.push(b'\n');
            let mut output = std::io::stdout().lock();
            // When the app is gone, so is this worker's input, and that ends it.
            let _ = output.write_all(&line).and_then(|()| output.flush());
        }
    });
    let build: BuildEngine = Box::new(move |request, on_model_load_failed| {
        build_engine(
            &request.selection,
            request.remote.as_ref(),
            &parts,
            on_model_load_failed,
        )
    });
    serve(received, post, build).await;
    // Never a return: tearing the process down around a decode that still runs is the crash the
    // original moved the engines out of the app for.
    std::process::exit(0)
}

/// Answers requests until one is `Shutdown`, or until the app is gone.
pub async fn serve(
    mut requests: mpsc::UnboundedReceiver<WorkerRequest>,
    post: Post,
    build: BuildEngine,
) {
    let (events, mut happened) = mpsc::unbounded_channel();
    let mut worker = Worker {
        post,
        build,
        events,
        open: Arc::default(),
        active: HashMap::new(),
        expired: HashSet::new(),
        warm: Vec::new(),
        loads: HashMap::new(),
        warming: HashMap::new(),
        next_load: 0,
        generation: 0,
    };
    loop {
        tokio::select! {
            biased;
            Some(event) = happened.recv() => worker.on_event(event),
            request = requests.recv() => match request {
                None | Some(WorkerRequest::Shutdown) => return,
                Some(request) => worker.on_request(request),
            },
        }
    }
}

/// Something the worker started came to its end.
enum Event {
    Loaded {
        load: u64,
        outcome: Result<Engine, EngineError>,
    },
    Finalized {
        id: u64,
        dictation_session_id: String,
        outcome: Result<String, EngineError>,
    },
    Expired {
        dictation_session_id: String,
    },
    /// A closed session has no decode running any more.
    Drained(Engine),
}

struct Session {
    engine: Engine,
    session: Arc<dyn EngineSession>,
    expiry: AbortHandle,
}

/// A request that waits for an engine.
struct Waiting {
    id: u64,
    /// The session to start, or `None` to only load.
    dictation_session_id: Option<String>,
    /// [`Worker::generation`] when it came.
    generation: u64,
}

struct Load {
    engine_key: String,
    warm_cap: usize,
    /// The request that started the load comes first.
    waiting: Vec<Waiting>,
}

struct Worker {
    post: Post,
    build: BuildEngine,
    events: mpsc::UnboundedSender<Event>,
    /// The sessions whose texts still count. Engines read it from their own threads.
    open: Arc<Mutex<HashSet<String>>>,
    active: HashMap<String, Session>,
    /// Sessions the time limit closed, until the app asks for them.
    expired: HashSet<String>,
    /// The loaded engines by key, the one used last at the end.
    warm: Vec<(String, Engine)>,
    loads: HashMap<u64, Load>,
    /// The running load of each key.
    warming: HashMap<String, u64>,
    next_load: u64,
    /// Goes up when the loaded engines are let go of, so a load that was running then is not kept.
    generation: u64,
}

impl Worker {
    fn on_request(&mut self, request: WorkerRequest) {
        match request {
            WorkerRequest::CreateSession {
                id,
                dictation_session_id,
                engine,
            } => self.ensure_engine(id, Some(dictation_session_id), &engine),
            WorkerRequest::Prewarm { id, engine } => self.ensure_engine(id, None, &engine),
            WorkerRequest::Push {
                dictation_session_id,
                pcm,
            } => {
                if let Some(entry) = self.active.get(&dictation_session_id) {
                    entry.session.push(&pcm);
                }
            }
            WorkerRequest::Finalize {
                id,
                dictation_session_id,
            } => self.finalize(id, dictation_session_id),
            WorkerRequest::Cancel {
                dictation_session_id,
            } => {
                self.expired.remove(&dictation_session_id);
                self.close(&dictation_session_id);
            }
            WorkerRequest::DisposeWarm => {
                self.generation += 1;
                self.warming.clear();
                for (_, engine) in std::mem::take(&mut self.warm) {
                    self.dispose_unused(&engine);
                }
            }
            WorkerRequest::Shutdown => {}
        }
    }

    fn on_event(&mut self, event: Event) {
        match event {
            Event::Loaded { load, outcome } => self.on_loaded(load, outcome),
            Event::Finalized {
                id,
                dictation_session_id,
                outcome,
            } => self.on_finalized(id, &dictation_session_id, outcome),
            Event::Expired {
                dictation_session_id,
            } => {
                if self.active.contains_key(&dictation_session_id) {
                    self.expired.insert(dictation_session_id.clone());
                    self.close(&dictation_session_id);
                }
            }
            Event::Drained(engine) => self.dispose_unused(&engine),
        }
    }

    /// Finds the engine loaded, waits for a load that runs, or starts one.
    fn ensure_engine(
        &mut self,
        id: u64,
        dictation_session_id: Option<String>,
        request: &EnsureEngine,
    ) {
        let waiting = Waiting {
            id,
            dictation_session_id,
            generation: self.generation,
        };
        let key = &request.engine_key;
        if let Some(position) = self.warm.iter().position(|(warm_key, _)| warm_key == key) {
            let entry = self.warm.remove(position);
            let engine = Arc::clone(&entry.1);
            self.warm.push(entry);
            self.answer(waiting, &engine);
            return;
        }
        if let Some(load) = self
            .warming
            .get(key)
            .and_then(|load| self.loads.get_mut(load))
        {
            load.waiting.push(waiting);
            return;
        }

        let post = Arc::clone(&self.post);
        let on_model_load_failed = Arc::new(move |model_id: &str| {
            post(WorkerReply::ModelLoadFailed {
                model_id: model_id.to_owned(),
            });
        });
        let engine = match (self.build)(request, on_model_load_failed) {
            Ok(engine) => engine,
            Err(error) => return self.refuse(id, &error),
        };
        self.next_load += 1;
        let load = self.next_load;
        self.warming.insert(key.clone(), load);
        self.loads.insert(
            load,
            Load {
                engine_key: key.clone(),
                warm_cap: request.warm_cap,
                waiting: vec![waiting],
            },
        );
        let models = request.models.clone();
        let mut loading: BoxFuture<Result<Engine, EngineError>> = Box::pin(async move {
            let outcome = engine.load(models).await;
            if outcome.is_err() {
                engine.dispose().await;
            }
            outcome.map(|()| engine)
        });
        if let Some(outcome) = at_once(&mut loading) {
            return self.on_loaded(load, outcome);
        }
        let events = self.events.clone();
        tokio::spawn(async move {
            let outcome = loading.await;
            let _ = events.send(Event::Loaded { load, outcome });
        });
    }

    fn on_loaded(&mut self, load: u64, outcome: Result<Engine, EngineError>) {
        let Some(load) = self.loads.remove(&load) else {
            return;
        };
        // Kept from the original: this goes by the key, so after a `DisposeWarm` it can forget a
        // newer load of the same engine. A third request would then load it once more.
        self.warming.remove(&load.engine_key);
        let engine = match outcome {
            Ok(engine) => engine,
            Err(error) => {
                for waiting in load.waiting {
                    self.refuse(waiting.id, &error);
                }
                return;
            }
        };
        if load.waiting.first().map(|first| first.generation) == Some(self.generation) {
            // One that is there already is replaced where it stands, as a `Map` does.
            match self
                .warm
                .iter_mut()
                .find(|(key, _)| *key == load.engine_key)
            {
                Some((_, warm)) => *warm = Arc::clone(&engine),
                None => self.warm.push((load.engine_key, Arc::clone(&engine))),
            }
            while self.warm.len() > load.warm_cap {
                let (_, oldest) = self.warm.remove(0);
                self.dispose_unused(&oldest);
            }
        }
        for waiting in load.waiting {
            self.answer(waiting, &engine);
        }
        // Lets go of it when it was not kept and no session has taken it.
        self.dispose_unused(&engine);
    }

    /// Gives a request its engine.
    fn answer(&mut self, waiting: Waiting, engine: &Engine) {
        let id = waiting.id;
        let Some(dictation_session_id) = waiting.dictation_session_id else {
            (self.post)(WorkerReply::Result { id, text: None });
            return;
        };
        let session = match engine.create_session(self.session_options(&dictation_session_id)) {
            Ok(session) => session,
            Err(error) => return self.refuse(id, &error),
        };
        let (events, expiring) = (self.events.clone(), dictation_session_id.clone());
        let expiry = tokio::spawn(async move {
            tokio::time::sleep(SESSION_LIMIT).await;
            let _ = events.send(Event::Expired {
                dictation_session_id: expiring,
            });
        })
        .abort_handle();
        lock(&self.open).insert(dictation_session_id.clone());
        self.active.insert(
            dictation_session_id,
            Session {
                engine: Arc::clone(engine),
                session,
                expiry,
            },
        );
        (self.post)(WorkerReply::Result { id, text: None });
    }

    /// The engine's texts and steps go out only while the session is open.
    fn session_options(&self, dictation_session_id: &str) -> SessionOptions {
        let post_if_open = {
            let (open, post) = (Arc::clone(&self.open), Arc::clone(&self.post));
            let session = dictation_session_id.to_owned();
            move |reply: WorkerReply| {
                let open = lock(&open);
                if open.contains(&session) {
                    post(reply);
                }
            }
        };
        let (partials, steps) = (post_if_open.clone(), post_if_open);
        let (partial_session, step_session) = (
            dictation_session_id.to_owned(),
            dictation_session_id.to_owned(),
        );
        SessionOptions {
            on_partial: Arc::new(move |text| {
                partials(WorkerReply::Partial {
                    dictation_session_id: partial_session.clone(),
                    text,
                });
            }),
            on_finalize_step: Arc::new(move |step| {
                steps(WorkerReply::FinalizeStep {
                    dictation_session_id: step_session.clone(),
                    step,
                });
            }),
        }
    }

    fn finalize(&mut self, id: u64, dictation_session_id: String) {
        let Some(entry) = self.active.get(&dictation_session_id) else {
            // Never an empty text: the user would lose their words without a sign.
            let message = if self.expired.remove(&dictation_session_id) {
                "The dictation session was closed after ten minutes without a finalize"
            } else {
                "The dictation worker restarted before this session finished"
            };
            (self.post)(WorkerReply::Error {
                id,
                message: message.to_owned(),
            });
            return;
        };
        (self.post)(WorkerReply::FinalizeStep {
            dictation_session_id: dictation_session_id.clone(),
            step: crate::engines::FinalizeStep::Decode,
        });
        let mut text = entry.session.finalize();
        if let Some(outcome) = at_once(&mut text) {
            return self.on_finalized(id, &dictation_session_id, outcome);
        }
        let events = self.events.clone();
        tokio::spawn(async move {
            let _ = events.send(Event::Finalized {
                id,
                dictation_session_id,
                outcome: text.await,
            });
        });
    }

    fn on_finalized(
        &mut self,
        id: u64,
        dictation_session_id: &str,
        outcome: Result<String, EngineError>,
    ) {
        match outcome {
            Ok(text) => (self.post)(WorkerReply::Result {
                id,
                text: Some(text),
            }),
            Err(error) => self.refuse(id, &error),
        }
        self.close(dictation_session_id);
    }

    /// Ends a session. Its engine is let go of once no decode of the session runs.
    fn close(&mut self, dictation_session_id: &str) {
        lock(&self.open).remove(dictation_session_id);
        let Some(entry) = self.active.remove(dictation_session_id) else {
            return;
        };
        entry.expiry.abort();
        entry.session.cancel();
        let events = self.events.clone();
        tokio::spawn(async move {
            // In a task of its own, so that a panic in it still lets go of the engine. The hook has written that panic down.
            let _ = tokio::spawn(entry.session.drain()).await;
            let _ = events.send(Event::Drained(entry.engine));
        });
    }

    /// Lets go of an engine that is neither kept loaded nor in a session.
    fn dispose_unused(&self, engine: &Engine) {
        let is_same = |other: &Engine| Arc::ptr_eq(other, engine);
        let in_use = self.warm.iter().any(|(_, warm)| is_same(warm))
            || self.active.values().any(|entry| is_same(&entry.engine));
        if !in_use {
            tokio::spawn(engine.dispose());
        }
    }

    fn refuse(&self, id: u64, error: &EngineError) {
        (self.post)(WorkerReply::Error {
            id,
            message: error.to_string(),
        });
    }
}

/// The answer, when it waits for nothing. In the original such an answer is there before the next
/// message is, so the worker takes it before the next request.
fn at_once<Answer>(answer: &mut BoxFuture<Answer>) -> Option<Answer> {
    match answer
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(answer) => Some(answer),
        Poll::Pending => None,
    }
}
