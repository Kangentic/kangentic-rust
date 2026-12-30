//! The worker loop with fake engines, on a held clock. The cases are those of the original's
//! `dictation-worker` test.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_shared_types::{DictationEngineId, DictationModelEngineKind};
use kangentic_transcription::engines::{
    BoxFuture, EngineError, EngineSession, FinalizeStep, ResolvedModel, SessionOptions,
    TranscriptionEngine,
};
use kangentic_transcription::messages::{EnsureEngine, WorkerReply, WorkerRequest};
use kangentic_transcription::selection::{EngineSelection, engine_info};
use kangentic_transcription::worker::{BuildEngine, serve};
use serde_json::json;
use tokio::sync::{mpsc, watch};

type Calls = Arc<Mutex<Vec<String>>>;

/// An engine named by its key and a count. It writes what happens to it to the shared list.
struct FakeEngine {
    name: String,
    calls: Calls,
    gates: Gates,
    options: Arc<Mutex<Option<SessionOptions>>>,
}

/// What the test holds back or lets fail.
#[derive(Clone)]
struct Gates {
    load: watch::Sender<bool>,
    finalize: watch::Sender<bool>,
    drain: watch::Sender<bool>,
    refuse_load: Arc<Mutex<bool>>,
    refuse_session: Arc<Mutex<bool>>,
    refuse_text: Arc<Mutex<bool>>,
    crash_in_drain: Arc<Mutex<bool>>,
}

struct FakeSession {
    engine: String,
    calls: Calls,
    gates: Gates,
}

async fn open(gate: watch::Receiver<bool>) {
    let mut gate = gate;
    gate.wait_for(|open| *open).await.unwrap();
}

fn note(calls: &Calls, call: String) {
    calls.lock().unwrap().push(call);
}

impl TranscriptionEngine for FakeEngine {
    fn load(&self, _models: Vec<ResolvedModel>) -> BoxFuture<Result<(), EngineError>> {
        note(&self.calls, format!("load {}", self.name));
        let (gate, refuse) = (
            self.gates.load.subscribe(),
            *self.gates.refuse_load.lock().unwrap(),
        );
        Box::pin(async move {
            open(gate).await;
            if refuse {
                return Err(EngineError::Library("load blew up".to_owned()));
            }
            Ok(())
        })
    }

    fn create_session(
        &self,
        options: SessionOptions,
    ) -> Result<Arc<dyn EngineSession>, EngineError> {
        if *self.gates.refuse_session.lock().unwrap() {
            return Err(EngineError::NotLoaded("Fake engine"));
        }
        note(&self.calls, format!("session {}", self.name));
        *self.options.lock().unwrap() = Some(options);
        Ok(Arc::new(FakeSession {
            engine: self.name.clone(),
            calls: Arc::clone(&self.calls),
            gates: self.gates.clone(),
        }))
    }

    fn dispose(&self) -> BoxFuture<()> {
        note(&self.calls, format!("dispose {}", self.name));
        Box::pin(async {})
    }
}

impl EngineSession for FakeSession {
    fn push(&self, pcm: &[i16]) {
        note(&self.calls, format!("push {pcm:?}"));
    }

    fn finalize(&self) -> BoxFuture<Result<String, EngineError>> {
        let (gate, refuse) = (
            self.gates.finalize.subscribe(),
            *self.gates.refuse_text.lock().unwrap(),
        );
        let text = format!("words of {}", self.engine);
        Box::pin(async move {
            open(gate).await;
            if refuse {
                return Err(EngineError::Library("decode blew up".to_owned()));
            }
            Ok(text)
        })
    }

    fn cancel(&self) {
        note(&self.calls, "end session".to_owned());
    }

    fn drain(&self) -> BoxFuture<()> {
        let (gate, crash) = (
            self.gates.drain.subscribe(),
            *self.gates.crash_in_drain.lock().unwrap(),
        );
        Box::pin(async move {
            open(gate).await;
            assert!(!crash, "a drain that fails on purpose");
        })
    }
}

struct Worker {
    requests: mpsc::UnboundedSender<WorkerRequest>,
    replies: Arc<Mutex<Vec<WorkerReply>>>,
    calls: Calls,
    gates: Gates,
    options: Arc<Mutex<Option<SessionOptions>>>,
    refused_model: Arc<Mutex<Option<Refused>>>,
    running: tokio::task::JoinHandle<()>,
}

type Refused = Arc<dyn Fn(&str) + Send + Sync>;

fn start() -> Worker {
    let gates = Gates {
        load: watch::Sender::new(true),
        finalize: watch::Sender::new(true),
        drain: watch::Sender::new(true),
        refuse_load: Arc::default(),
        refuse_session: Arc::default(),
        refuse_text: Arc::default(),
        crash_in_drain: Arc::default(),
    };
    let (requests, received) = mpsc::unbounded_channel();
    let replies = Arc::new(Mutex::new(Vec::new()));
    let (calls, options) = (Calls::default(), Arc::default());
    let refused_model: Arc<Mutex<Option<Refused>>> = Arc::default();
    let build: BuildEngine = {
        let (calls, gates) = (Arc::clone(&calls), gates.clone());
        let (options, refused_model) = (Arc::clone(&options), Arc::clone(&refused_model));
        let built = Mutex::new(0);
        Box::new(move |request, on_model_load_failed| {
            *refused_model.lock().unwrap() = Some(on_model_load_failed);
            let mut built = built.lock().unwrap();
            *built += 1;
            Ok(Arc::new(FakeEngine {
                name: format!("{}{built}", request.engine_key),
                calls: Arc::clone(&calls),
                gates: gates.clone(),
                options: Arc::clone(&options),
            }))
        })
    };
    let posted = Arc::clone(&replies);
    let running = tokio::spawn(serve(
        received,
        Arc::new(move |reply| posted.lock().unwrap().push(reply)),
        build,
    ));
    Worker {
        requests,
        replies,
        calls,
        gates,
        options,
        refused_model,
        running,
    }
}

fn engine(key: &str) -> Box<EnsureEngine> {
    Box::new(EnsureEngine {
        engine_key: key.to_owned(),
        selection: EngineSelection {
            id: DictationEngineId::Hybrid,
            info: engine_info(DictationEngineId::Hybrid),
            models: Vec::new(),
            live_model_id: Some("streaming-zipformer-en".to_owned()),
            live_model_kind: Some(DictationModelEngineKind::OnlineTransducer),
            final_model_id: None,
            is_remote: false,
            language: "en".to_owned(),
        },
        models: Vec::new(),
        remote: None,
        warm_cap: 2,
    })
}

fn create(id: u64, session: &str, key: &str) -> WorkerRequest {
    WorkerRequest::CreateSession {
        id,
        dictation_session_id: session.to_owned(),
        engine: engine(key),
    }
}

fn prewarm(id: u64, key: &str) -> WorkerRequest {
    WorkerRequest::Prewarm {
        id,
        engine: engine(key),
    }
}

fn finalize(id: u64, session: &str) -> WorkerRequest {
    WorkerRequest::Finalize {
        id,
        dictation_session_id: session.to_owned(),
    }
}

fn cancel(session: &str) -> WorkerRequest {
    WorkerRequest::Cancel {
        dictation_session_id: session.to_owned(),
    }
}

fn result(id: u64) -> WorkerReply {
    WorkerReply::Result { id, text: None }
}

fn text(id: u64, text: &str) -> WorkerReply {
    WorkerReply::Result {
        id,
        text: Some(text.to_owned()),
    }
}

fn failed(id: u64, message: &str) -> WorkerReply {
    WorkerReply::Error {
        id,
        message: message.to_owned(),
    }
}

fn step(session: &str, step: FinalizeStep) -> WorkerReply {
    WorkerReply::FinalizeStep {
        dictation_session_id: session.to_owned(),
        step,
    }
}

async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

impl Worker {
    /// Sends requests in one go, then lets the worker do what it can.
    async fn send(&self, requests: impl IntoIterator<Item = WorkerRequest>) {
        for request in requests {
            self.requests.send(request).unwrap();
        }
        settle().await;
    }

    /// The replies since the last look.
    fn replies(&self) -> Vec<WorkerReply> {
        std::mem::take(&mut self.replies.lock().unwrap())
    }

    /// What happened to engines and sessions since the last look.
    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut self.calls.lock().unwrap())
    }

    async fn open(&self, gate: &watch::Sender<bool>) {
        gate.send_replace(true);
        settle().await;
    }

    fn options(&self) -> SessionOptions {
        self.options.lock().unwrap().clone().unwrap()
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_takes_sound_and_gives_its_text_and_the_engine_stays() {
    let worker = start();
    worker.send([create(1, "d1", "a")]).await;
    assert_eq!(worker.replies(), [result(1)]);
    let push = |session: &str| WorkerRequest::Push {
        dictation_session_id: session.to_owned(),
        pcm: vec![1, -2, 3],
    };
    worker.send([push("d1"), push("unknown")]).await;
    (worker.options().on_partial)("hel".to_owned());
    (worker.options().on_finalize_step)(FinalizeStep::FinalLoadWait);
    worker.send([finalize(2, "d1")]).await;
    let partial = WorkerReply::Partial {
        dictation_session_id: "d1".to_owned(),
        text: "hel".to_owned(),
    };
    assert_eq!(
        worker.replies(),
        [
            partial,
            step("d1", FinalizeStep::FinalLoadWait),
            step("d1", FinalizeStep::Decode),
            text(2, "words of a1"),
        ]
    );
    assert_eq!(
        worker.calls(),
        ["load a1", "session a1", "push [1, -2, 3]", "end session"]
    );

    worker.send([create(3, "d2", "a")]).await;
    assert_eq!(worker.calls(), ["session a1"]);
}

#[tokio::test(start_paused = true)]
async fn an_ended_session_says_nothing_more() {
    for ending in [finalize(2, "d1"), cancel("d1")] {
        let worker = start();
        worker.send([create(1, "d1", "a")]).await;
        let options = worker.options();
        worker.send([ending]).await;
        worker.replies();
        (options.on_partial)("late".to_owned());
        (options.on_finalize_step)(FinalizeStep::LiveFallback);
        assert_eq!(worker.replies(), []);
    }
}

#[tokio::test(start_paused = true)]
async fn a_refused_model_is_named_with_no_request() {
    let worker = start();
    worker.send([prewarm(1, "a")]).await;
    worker.replies();
    let refused = worker.refused_model.lock().unwrap().clone().unwrap();
    refused("parakeet-tdt-0.6b-v3");
    let reply = WorkerReply::ModelLoadFailed {
        model_id: "parakeet-tdt-0.6b-v3".to_owned(),
    };
    assert_eq!(worker.replies(), [reply]);
}

#[tokio::test(start_paused = true)]
async fn a_failure_at_each_stage_is_an_error() {
    let worker = start();
    worker.send([finalize(9, "never-created")]).await;
    let restarted = "The dictation worker restarted before this session finished";
    assert_eq!(worker.replies(), [failed(9, restarted)]);

    *worker.gates.refuse_load.lock().unwrap() = true;
    worker.gates.load.send_replace(false);
    worker.send([create(1, "d1", "a"), prewarm(2, "a")]).await;
    worker.open(&worker.gates.load).await;
    assert_eq!(
        worker.replies(),
        [failed(1, "load blew up"), failed(2, "load blew up")]
    );
    assert_eq!(worker.calls(), ["load a1", "dispose a1"]);
    *worker.gates.refuse_load.lock().unwrap() = false;

    // The engine is loaded and stays, though its session was refused.
    *worker.gates.refuse_session.lock().unwrap() = true;
    worker.send([create(3, "d1", "a")]).await;
    assert_eq!(worker.replies(), [failed(3, "Fake engine not loaded")]);
    assert_eq!(worker.calls(), ["load a2"]);
    *worker.gates.refuse_session.lock().unwrap() = false;

    *worker.gates.refuse_text.lock().unwrap() = true;
    worker.send([create(4, "d1", "a"), finalize(5, "d1")]).await;
    let step = step("d1", FinalizeStep::Decode);
    assert_eq!(
        worker.replies(),
        [result(4), step, failed(5, "decode blew up")]
    );
    assert_eq!(worker.calls(), ["session a2", "end session"]);
}

/// A streaming engine loads and finalizes without a wait. In the original both have ended before the
/// next message is read.
#[tokio::test(start_paused = true)]
async fn what_waits_for_nothing_ends_before_the_next_request() {
    let worker = start();
    worker.send([create(1, "d1", "a"), cancel("d1")]).await;
    assert_eq!(worker.calls(), ["load a1", "session a1", "end session"]);

    let push = WorkerRequest::Push {
        dictation_session_id: "d2".to_owned(),
        pcm: vec![1],
    };
    worker.replies();
    worker
        .send([create(2, "d2", "a"), finalize(3, "d2"), push])
        .await;
    assert_eq!(worker.calls(), ["session a1", "end session"]);
    let step = step("d2", FinalizeStep::Decode);
    assert_eq!(worker.replies(), [result(2), step, text(3, "words of a1")]);
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_is_not_kept_is_let_go_of_once() {
    let worker = start();
    *worker.gates.refuse_session.lock().unwrap() = true;
    worker.gates.load.send_replace(false);
    worker
        .send([create(1, "d1", "a"), WorkerRequest::DisposeWarm])
        .await;
    worker.open(&worker.gates.load).await;
    assert_eq!(worker.calls(), ["load a1", "dispose a1"]);
}

#[tokio::test(start_paused = true)]
async fn requests_for_one_engine_share_its_load() {
    let worker = start();
    worker.gates.load.send_replace(false);
    worker.send([prewarm(1, "a"), prewarm(2, "a")]).await;
    assert_eq!(worker.replies(), []);
    worker.open(&worker.gates.load).await;
    assert_eq!(worker.replies(), [result(1), result(2)]);
    worker.send([prewarm(3, "a")]).await;
    assert_eq!(worker.replies(), [result(3)]);
    assert_eq!(worker.calls(), ["load a1"]);
}

#[tokio::test(start_paused = true)]
async fn past_the_cap_the_engine_used_longest_ago_goes() {
    let worker = start();
    worker.send([prewarm(1, "a")]).await;
    worker.send([prewarm(2, "b")]).await;
    worker.send([prewarm(3, "a")]).await;
    worker.send([prewarm(4, "c")]).await;
    assert_eq!(
        worker.calls(),
        ["load a1", "load b2", "load c3", "dispose b2"]
    );
}

#[tokio::test(start_paused = true)]
async fn letting_go_waits_for_the_session_and_its_last_decode() {
    for crash in [false, true] {
        let worker = start();
        *worker.gates.crash_in_drain.lock().unwrap() = crash;
        worker.gates.drain.send_replace(false);
        worker.send([create(1, "d1", "a")]).await;
        worker.send([WorkerRequest::DisposeWarm]).await;
        assert_eq!(worker.calls(), ["load a1", "session a1"]);

        let push = WorkerRequest::Push {
            dictation_session_id: "d1".to_owned(),
            pcm: vec![0],
        };
        worker.send([cancel("d1"), push]).await;
        assert_eq!(worker.calls(), ["end session"]);
        worker.open(&worker.gates.drain).await;
        assert_eq!(worker.calls(), ["dispose a1"]);
    }
}

#[tokio::test(start_paused = true)]
async fn an_engine_let_go_of_during_its_load_is_not_kept() {
    let worker = start();
    worker.gates.load.send_replace(false);
    worker
        .send([prewarm(1, "a"), WorkerRequest::DisposeWarm])
        .await;
    worker.open(&worker.gates.load).await;
    assert_eq!(worker.replies(), [result(1)]);
    assert_eq!(worker.calls(), ["load a1", "dispose a1"]);
    worker.send([prewarm(2, "a")]).await;
    assert_eq!(worker.calls(), ["load a2"]);
}

#[tokio::test(start_paused = true)]
async fn a_session_keeps_an_engine_let_go_of_during_its_load() {
    for requests in [
        vec![create(1, "d1", "a"), WorkerRequest::DisposeWarm],
        vec![
            prewarm(7, "a"),
            create(1, "d1", "a"),
            WorkerRequest::DisposeWarm,
        ],
    ] {
        let worker = start();
        worker.gates.load.send_replace(false);
        worker.send(requests).await;
        worker.open(&worker.gates.load).await;
        assert!(worker.replies().contains(&result(1)));
        assert_eq!(worker.calls(), ["load a1", "session a1"]);
        worker.send([finalize(2, "d1")]).await;
        assert_eq!(worker.replies()[1], text(2, "words of a1"));
        assert_eq!(worker.calls(), ["end session", "dispose a1"]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_nobody_ends_is_closed_after_ten_minutes() {
    let worker = start();
    worker.send([create(1, "d1", "a")]).await;
    tokio::time::advance(Duration::from_secs(599)).await;
    settle().await;
    assert_eq!(worker.calls(), ["load a1", "session a1"]);
    tokio::time::advance(Duration::from_secs(1)).await;
    settle().await;
    assert_eq!(worker.calls(), ["end session"]);
    worker.replies();

    worker.send([finalize(2, "d1"), finalize(3, "d1")]).await;
    let closed = "The dictation session was closed after ten minutes without a finalize";
    let restarted = "The dictation worker restarted before this session finished";
    assert_eq!(worker.replies(), [failed(2, closed), failed(3, restarted)]);
}

#[tokio::test(start_paused = true)]
async fn a_session_that_ended_is_not_closed_again() {
    let worker = start();
    worker.send([create(1, "d1", "a")]).await;
    worker.send([finalize(2, "d1")]).await;
    worker.calls();
    tokio::time::advance(Duration::from_secs(601)).await;
    settle().await;
    assert_eq!(worker.calls(), Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn it_ends_when_told_to_and_when_the_app_is_gone() {
    let worker = start();
    worker.send([WorkerRequest::Shutdown]).await;
    worker.running.await.unwrap();

    let worker = start();
    drop(worker.requests);
    worker.running.await.unwrap();
}

#[test]
fn messages_read_back() {
    let mut request = engine("a");
    request.selection.models =
        vec![kangentic_transcription::models::registry::get_model("whisper-tiny-en").unwrap()];
    request.models = vec![ResolvedModel {
        id: "whisper-tiny-en".to_owned(),
        engine_id: "hybrid".to_owned(),
        kind: DictationModelEngineKind::OfflineWhisper,
        paths: HashMap::from([("tokens".to_owned(), "C:\\Users\\dev\\tökens.txt".to_owned())]),
    }];
    let requests = [
        WorkerRequest::CreateSession {
            id: 1,
            dictation_session_id: "d1".to_owned(),
            engine: request.clone(),
        },
        WorkerRequest::Prewarm {
            id: 2,
            engine: request,
        },
        WorkerRequest::Push {
            dictation_session_id: "d1".to_owned(),
            pcm: vec![i16::MIN, 0, i16::MAX],
        },
        finalize(3, "d1"),
        cancel("d1"),
        WorkerRequest::DisposeWarm,
        WorkerRequest::Shutdown,
    ];
    for request in requests {
        let line = serde_json::to_string(&request).unwrap();
        assert!(!line.contains('\n'), "{line}");
        assert_eq!(
            serde_json::from_str::<WorkerRequest>(&line).unwrap(),
            request
        );
    }
    for (reply, expected) in [
        (result(1), json!({"type": "result", "id": 1})),
        (
            text(1, "hi"),
            json!({"type": "result", "id": 1, "text": "hi"}),
        ),
        (
            failed(1, "no"),
            json!({"type": "error", "id": 1, "message": "no"}),
        ),
        (
            WorkerReply::ModelLoadFailed {
                model_id: "m".to_owned(),
            },
            json!({"type": "model-load-failed", "modelId": "m"}),
        ),
        (
            step("d1", FinalizeStep::LiveFallback),
            json!({"type": "finalize-step", "dictationSessionId": "d1", "step": "live_fallback"}),
        ),
    ] {
        assert_eq!(serde_json::to_value(&reply).unwrap(), expected);
        assert_eq!(
            serde_json::from_value::<WorkerReply>(expected).unwrap(),
            reply
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_text_that_takes_a_while_arrives_and_the_worker_answers_meanwhile() {
    let worker = start();
    worker.gates.finalize.send_replace(false);
    worker
        .send([
            create(1, "d1", "a"),
            finalize(2, "d1"),
            prewarm(3, "a"),
            cancel("nobody"),
        ])
        .await;
    assert_eq!(
        worker.replies(),
        [result(1), step("d1", FinalizeStep::Decode), result(3)]
    );
    worker.open(&worker.gates.finalize).await;
    assert_eq!(worker.replies(), [text(2, "words of a1")]);
    assert_eq!(worker.calls(), ["load a1", "session a1", "end session"]);
}

#[tokio::test(start_paused = true)]
async fn settings_that_make_no_engine_are_told_to_the_request() {
    let (requests, received) = mpsc::unbounded_channel();
    let (posted, mut replies) = mpsc::unbounded_channel();
    let build: BuildEngine = Box::new(|_, _| Err(EngineError::NoSlots));
    tokio::spawn(serve(
        received,
        Arc::new(move |reply| posted.send(reply).unwrap()),
        build,
    ));
    requests.send(create(1, "d1", "a")).unwrap();
    assert_eq!(
        replies.recv().await,
        Some(failed(
            1,
            "Hybrid engine requires at least a live or a final engine"
        ))
    );
}

/// Two loads of one engine can overlap after the loaded ones were let go of, as in 0.74.0.
#[tokio::test(start_paused = true)]
async fn of_two_loads_that_overlap_the_later_engine_is_the_one_kept() {
    let shared = start();
    let loads: Arc<Mutex<Vec<watch::Sender<bool>>>> = Arc::default();
    let build: BuildEngine = {
        let (calls, gates) = (Arc::clone(&shared.calls), shared.gates.clone());
        let loads = Arc::clone(&loads);
        Box::new(move |request, _| {
            let mut loads = loads.lock().unwrap();
            let mut own = gates.clone();
            own.load = watch::Sender::new(false);
            loads.push(own.load.clone());
            Ok(Arc::new(FakeEngine {
                name: format!("{}{}", request.engine_key, loads.len()),
                calls: Arc::clone(&calls),
                gates: own,
                options: Arc::default(),
            }))
        })
    };
    let (requests, received) = mpsc::unbounded_channel();
    tokio::spawn(serve(received, Arc::new(|_| {}), build));
    let send = |request| requests.send(request).unwrap();
    let load_ends = |number: usize| {
        loads.lock().unwrap()[number].send_replace(true);
    };

    send(prewarm(1, "a"));
    send(WorkerRequest::DisposeWarm);
    send(prewarm(2, "a"));
    settle().await;
    load_ends(0);
    settle().await;
    // The end of the first load made the worker forget the second, so this starts a third.
    send(prewarm(3, "a"));
    settle().await;
    load_ends(1);
    settle().await;
    load_ends(2);
    settle().await;
    shared.calls();
    send(create(4, "d1", "a"));
    settle().await;
    assert_eq!(shared.calls(), ["session a3"]);
}
