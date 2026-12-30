//! How the engines behave over time, on a fake speech library and fake engines. The cases are those of
//! the original's `chunked-offline-engine`, `hybrid-engine`, `sherpa-online-engine`,
//! `sherpa-whisper-engine`, `engine-build` and `dictation-live-slot-integration` tests.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_shared_types::DictationModelEngineKind;
use kangentic_transcription::engines::{
    BoxFuture, ChunkedOfflineEngine, CloudAnswer, CloudHttp, CloudRequest, EngineError,
    EngineParts, EngineSession, FinalizeStep, HybridEngine, HybridSlot, OfflineEngine,
    OnlineEngine, ResolvedModel, SessionOptions, StubEngine, TranscriptionEngine, build_engine,
};
use kangentic_transcription::selection::select_engine;
use kangentic_transcription::speech::{
    OfflineConfig, OfflineRecognizer, OnlineConfig, OnlineRecognizer, OnlineStream,
    RecognizerError, SpeechLibrary, UnreadableResult,
};
use serde_json::json;

const SECOND: usize = 16_000;

fn model(id: &str, kind: DictationModelEngineKind) -> ResolvedModel {
    ResolvedModel {
        id: id.to_owned(),
        engine_id: "hybrid".to_owned(),
        kind,
        paths: HashMap::new(),
    }
}

/// Lets every task that can run do so. The clock is held, so nothing waits here.
async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

async fn pass(milliseconds: u64) {
    settle().await;
    tokio::time::advance(Duration::from_millis(milliseconds)).await;
    settle().await;
}

/// Waits for something another thread does. The held clock does not move meanwhile.
async fn until(done: impl Fn() -> bool) {
    for _ in 0..5000 {
        if done() {
            return settle().await;
        }
        std::thread::sleep(Duration::from_millis(1));
        settle().await;
    }
    panic!("it never happened");
}

/// What the fake library was asked.
#[derive(Default)]
struct Asked {
    calls: Vec<String>,
    /// The samples of each offline decode.
    decodes: Vec<usize>,
    running: usize,
    most_running: usize,
}

/// A library whose offline decodes wait for the test to send their text.
struct FakeLibrary {
    asked: Arc<Mutex<Asked>>,
    texts: Arc<Mutex<Receiver<String>>>,
    online_texts: Arc<Mutex<VecDeque<String>>>,
    refuse: bool,
}

fn fake_library() -> (Arc<FakeLibrary>, Sender<String>) {
    let (send, texts) = channel();
    let library = FakeLibrary {
        asked: Arc::default(),
        texts: Arc::new(Mutex::new(texts)),
        online_texts: Arc::default(),
        refuse: false,
    };
    (Arc::new(library), send)
}

impl FakeLibrary {
    fn decodes(&self) -> Vec<usize> {
        self.asked.lock().unwrap().decodes.clone()
    }
}

impl SpeechLibrary for FakeLibrary {
    fn online_recognizer(
        &self,
        config: &OnlineConfig,
    ) -> Result<Box<dyn OnlineRecognizer>, RecognizerError> {
        if self.refuse {
            return Err(RecognizerError::Refused(
                "Please check your config!".to_owned(),
            ));
        }
        let mut asked = self.asked.lock().unwrap();
        asked.calls.push(serde_json::to_string(config).unwrap());
        Ok(Box::new(FakeOnline {
            asked: Arc::clone(&self.asked),
            texts: Arc::clone(&self.online_texts),
        }))
    }

    fn offline_recognizer(
        &self,
        _config: &OfflineConfig,
    ) -> Result<Box<dyn OfflineRecognizer>, RecognizerError> {
        if self.refuse {
            return Err(RecognizerError::Refused(
                "Failed to create offline recognizer".to_owned(),
            ));
        }
        Ok(Box::new(FakeOffline {
            asked: Arc::clone(&self.asked),
            texts: Arc::clone(&self.texts),
        }))
    }
}

/// A result the library cannot be read from, when the test asks for one.
fn readable(text: String) -> Result<String, UnreadableResult> {
    if text == "unreadable" {
        serde_json::from_str::<String>("{")?;
    }
    Ok(text)
}

struct FakeOffline {
    asked: Arc<Mutex<Asked>>,
    texts: Arc<Mutex<Receiver<String>>>,
}

impl OfflineRecognizer for FakeOffline {
    fn decode(
        &self,
        options: &[(&str, &str)],
        samples: &[f32],
    ) -> Result<String, UnreadableResult> {
        {
            let mut asked = self.asked.lock().unwrap();
            asked.calls.push(format!("decode {options:?}"));
            asked.decodes.push(samples.len());
            asked.running += 1;
            asked.most_running = asked.most_running.max(asked.running);
        }
        let text = self.texts.lock().unwrap().recv();
        self.asked.lock().unwrap().running -= 1;
        // The test drops the sender, or sends this, for a decode that fails.
        let text = text.unwrap_or_default();
        assert_ne!(text, "crash", "a decode that fails on purpose");
        readable(text)
    }
}

#[derive(Clone)]
struct FakeOnline {
    asked: Arc<Mutex<Asked>>,
    texts: Arc<Mutex<VecDeque<String>>>,
}

impl FakeOnline {
    fn note(&self, call: String) {
        self.asked.lock().unwrap().calls.push(call);
    }
}

impl OnlineRecognizer for FakeOnline {
    fn stream(&self) -> Box<dyn OnlineStream> {
        self.note("stream".to_owned());
        Box::new(self.clone())
    }
}

impl OnlineStream for FakeOnline {
    fn set_option(&self, key: &str, value: &str) {
        self.note(format!("{key}={value}"));
    }

    fn accept_waveform(&self, samples: &[f32]) {
        self.note(format!("samples {}", samples.len()));
    }

    fn input_finished(&self) {
        self.note("finished".to_owned());
    }

    fn decode_ready(&self) {
        self.note("decode".to_owned());
    }

    fn text(&self) -> Result<String, UnreadableResult> {
        readable(self.texts.lock().unwrap().pop_front().unwrap_or_default())
    }
}

type Heard = Arc<Mutex<Vec<String>>>;

/// Options that keep every partial text.
fn listening() -> (SessionOptions, Heard) {
    let heard = Heard::default();
    let partials = Arc::clone(&heard);
    let options = SessionOptions::partials(move |text| partials.lock().unwrap().push(text));
    (options, heard)
}

async fn chunked(library: &Arc<FakeLibrary>) -> ChunkedOfflineEngine {
    let engine = ChunkedOfflineEngine::new(library.clone(), "en");
    let models = vec![model(
        "parakeet",
        DictationModelEngineKind::OfflineNemoTransducer,
    )];
    engine.load(models).await.unwrap();
    engine
}

#[tokio::test(start_paused = true)]
async fn a_live_pass_decodes_all_the_sound_so_far_and_shows_its_text() {
    let (library, texts) = fake_library();
    let engine = chunked(&library).await;
    let (options, heard) = listening();
    let session = engine.create_session(options).unwrap();
    session.push(&[0; 1600]);
    pass(349).await;
    assert!(library.decodes().is_empty());
    pass(1).await;
    until(|| library.decodes() == [1600]).await;
    texts.send("  hello there  ".to_owned()).unwrap();
    until(|| *heard.lock().unwrap() == ["hello there"]).await;

    session.push(&[0; 1600]);
    pass(350).await;
    until(|| library.decodes() == [1600, 3200]).await;
    // Nothing sets the language here, unlike the offline engine.
    assert_eq!(
        library.asked.lock().unwrap().calls,
        ["decode []", "decode []"]
    );
    session.cancel();
    drop(texts);
}

#[tokio::test(start_paused = true)]
async fn the_wait_after_a_pass_is_as_long_as_the_pass() {
    let (library, texts) = fake_library();
    let engine = chunked(&library).await;
    let (options, heard) = listening();
    let session = engine.create_session(options).unwrap();
    session.push(&[0; 1600]);
    pass(350).await;
    until(|| library.decodes().len() == 1).await;
    pass(1000).await;
    texts.send("slow".to_owned()).unwrap();
    until(|| heard.lock().unwrap().len() == 1).await;
    pass(999).await;
    assert_eq!(library.decodes().len(), 1);
    pass(1).await;
    until(|| library.decodes().len() == 2).await;

    // A quick pass still leaves 350 ms.
    pass(50).await;
    texts.send("quick".to_owned()).unwrap();
    until(|| heard.lock().unwrap().len() == 2).await;
    pass(349).await;
    assert_eq!(library.decodes().len(), 2);
    pass(1).await;
    until(|| library.decodes().len() == 3).await;
    session.cancel();
    drop(texts);
}

#[tokio::test(start_paused = true)]
async fn the_last_decode_waits_for_the_pass_before_it() {
    for first in ["a live text", "crash"] {
        let (library, texts) = fake_library();
        let engine = chunked(&library).await;
        let (options, heard) = listening();
        let session = engine.create_session(options).unwrap();
        session.push(&[0; 1600]);
        pass(350).await;
        until(|| library.decodes().len() == 1).await;

        let text = tokio::spawn(session.finalize());
        pass(5000).await;
        assert_eq!(
            library.decodes().len(),
            1,
            "it decoded beside the running pass"
        );
        texts.send(first.to_owned()).unwrap();
        until(|| library.decodes().len() == 2).await;
        texts.send("the kept text".to_owned()).unwrap();
        assert_eq!(text.await.unwrap().unwrap(), "the kept text");
        assert_eq!(library.asked.lock().unwrap().most_running, 1);
        assert!(heard.lock().unwrap().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn a_stopped_session_starts_no_pass() {
    let (library, texts) = fake_library();
    let engine = chunked(&library).await;
    let (options, heard) = listening();
    let first = engine.create_session(options.clone()).unwrap();
    let second = engine.create_session(options).unwrap();
    first.push(&[0; 1600]);
    second.push(&[0; 1600]);
    pass(350).await;
    until(|| library.decodes().len() == 2).await;

    // Letting go of the engine stops both loops, and a drain waits for the passes that run.
    engine.dispose().await;
    let drain = tokio::spawn(first.drain());
    settle().await;
    assert!(!drain.is_finished());
    texts.send("late".to_owned()).unwrap();
    texts.send("late".to_owned()).unwrap();
    until(|| drain.is_finished()).await;
    pass(10_000).await;
    assert_eq!(library.decodes().len(), 2);
    assert!(heard.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_session_with_no_sound_ends_with_no_text() {
    let (library, _texts) = fake_library();
    let engine = chunked(&library).await;
    let session = engine.create_session(listening().0).unwrap();
    assert_eq!(session.finalize().await.unwrap(), "");
    session.drain().await;
    assert!(library.decodes().is_empty());
}

#[tokio::test]
async fn the_offline_engine_decodes_once_in_its_language() {
    let (library, texts) = fake_library();
    let engine = OfflineEngine::new(library.clone(), "de");
    let kind = DictationModelEngineKind::OfflineCohereTranscribe;
    engine.load(vec![model("cohere", kind)]).await.unwrap();
    let session = engine.create_session(listening().0).unwrap();
    session.push(&[0; SECOND]);
    session.push(&[0; 5]);
    let text = session.finalize();
    let drain = tokio::spawn(session.drain());
    tokio::task::yield_now().await;
    assert!(!drain.is_finished());
    texts.send(" Hallo. ".to_owned()).unwrap();
    assert_eq!(text.await.unwrap(), "Hallo.");
    drain.await.unwrap();
    assert_eq!(library.decodes(), [SECOND + 5]);
    assert_eq!(
        library.asked.lock().unwrap().calls,
        [r#"decode [("language", "de")]"#]
    );

    let cancelled = engine.create_session(listening().0).unwrap();
    cancelled.push(&[0; 5]);
    cancelled.cancel();
    assert_eq!(cancelled.finalize().await.unwrap(), "");
}

#[tokio::test]
async fn the_streaming_engine_pads_the_sound_and_shows_each_new_text() {
    let (library, _texts) = fake_library();
    let engine = OnlineEngine::new(library.clone(), "de");
    let kind = DictationModelEngineKind::OnlineTransducer;
    engine.load(vec![model("nemotron", kind)]).await.unwrap();
    library.asked.lock().unwrap().calls.clear();
    let (options, heard) = listening();
    let session = engine.create_session(options).unwrap();
    let heard_texts = ["", "Hallo", "Hallo", "Hallo.  Du   da ", " Hallo.  Du da. "];
    library
        .online_texts
        .lock()
        .unwrap()
        .extend(heard_texts.map(str::to_owned));
    for _ in 0..4 {
        session.push(&[0; 320]);
    }
    // Sound that comes after the end goes nowhere.
    let text = session.finalize();
    library
        .online_texts
        .lock()
        .unwrap()
        .push_back("too late".to_owned());
    session.push(&[0; 320]);
    assert_eq!(text.await.unwrap(), "Hallo. Du da.");
    assert_eq!(*heard.lock().unwrap(), ["Hallo", "Hallo. Du da "]);
    let mut expected = vec!["stream", "language=de", "samples 9600", "decode"];
    expected.extend(["samples 320", "decode"].repeat(4));
    expected.extend(["samples 8000", "finished", "decode"]);
    assert_eq!(library.asked.lock().unwrap().calls, expected);
}

#[tokio::test]
async fn the_streaming_engine_loads_before_its_caller_goes_on() {
    let (library, _texts) = fake_library();
    let engine = OnlineEngine::new(library, "en");
    let mut load = engine.load(vec![model(
        "nemotron",
        DictationModelEngineKind::OnlineTransducer,
    )]);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(load.as_mut().poll(&mut context).is_ready());
}

#[tokio::test]
async fn a_result_that_cannot_be_read_is_an_error() {
    let (library, texts) = fake_library();
    let kind = DictationModelEngineKind::OnlineTransducer;
    let online = OnlineEngine::new(library.clone(), "en");
    online.load(vec![model("nemotron", kind)]).await.unwrap();
    let (options, heard) = listening();
    let session = online.create_session(options).unwrap();
    let results = ["unreadable", "Hello", "unreadable"].map(str::to_owned);
    library.online_texts.lock().unwrap().extend(results);
    session.push(&[0; 320]);
    session.push(&[0; 320]);
    assert_eq!(*heard.lock().unwrap(), ["Hello"]);
    assert!(matches!(
        session.finalize().await,
        Err(EngineError::Library(_))
    ));

    let offline = OfflineEngine::new(library, "en");
    let kind = DictationModelEngineKind::OfflineWhisper;
    offline.load(vec![model("whisper", kind)]).await.unwrap();
    let session = offline.create_session(listening().0).unwrap();
    session.push(&[0; 320]);
    texts.send("unreadable".to_owned()).unwrap();
    assert!(matches!(
        session.finalize().await,
        Err(EngineError::Library(_))
    ));
}

#[tokio::test]
async fn a_refused_model_is_named_and_a_missing_one_is_not() {
    let library = Arc::new(FakeLibrary {
        refuse: true,
        asked: Arc::default(),
        texts: Arc::new(Mutex::new(channel().1)),
        online_texts: Arc::default(),
    });
    let engines: [(Box<dyn TranscriptionEngine>, &str, &str, &str); 3] = [
        (
            Box::new(OnlineEngine::new(library.clone(), "en")),
            "Please check your config!",
            "sherpa-onnx streaming engine requires a model",
            "sherpa-onnx streaming engine not loaded",
        ),
        (
            Box::new(OfflineEngine::new(library.clone(), "en")),
            "Failed to create offline recognizer",
            "Offline engine requires a model",
            "Offline engine not loaded",
        ),
        (
            Box::new(ChunkedOfflineEngine::new(library.clone(), "en")),
            "Failed to create offline recognizer",
            "Chunked-offline live engine requires an offline model",
            "Chunked-offline live engine not loaded",
        ),
    ];
    for (engine, refused, missing, not_loaded) in engines {
        let models = vec![model("the-model", DictationModelEngineKind::OfflineWhisper)];
        assert_eq!(
            engine.load(models).await.unwrap_err(),
            EngineError::ModelLoad {
                model_id: "the-model".to_owned(),
                message: refused.to_owned()
            }
        );
        assert_eq!(
            engine.load(Vec::new()).await.unwrap_err().to_string(),
            missing
        );
        let error = engine.create_session(listening().0).err().unwrap();
        assert_eq!(error.to_string(), not_loaded);
    }
}

#[tokio::test(start_paused = true)]
async fn the_stub_says_its_sentence() {
    let (options, heard) = listening();
    let session = StubEngine.create_session(options).unwrap();
    pass(299).await;
    assert!(heard.lock().unwrap().is_empty());
    pass(1).await;
    pass(300).await;
    assert_eq!(*heard.lock().unwrap(), ["this", "this is"]);
    assert_eq!(
        session.finalize().await.unwrap(),
        "This is a test of dictation."
    );
    pass(5000).await;
    assert_eq!(heard.lock().unwrap().len(), 2);
}

/// An engine that writes down what happens to it, under its own name.
struct FakeEngine {
    name: &'static str,
    log: Heard,
    text: Result<&'static str, &'static str>,
    /// How each load ends. An empty list is a load that works.
    loads: Mutex<VecDeque<EngineError>>,
    /// A load waits for this when there is one.
    gate: Option<Arc<tokio::sync::Notify>>,
    refuse_session: bool,
    /// A load that breaks down, as a fault of the program does.
    crashes: bool,
    partial: Mutex<Option<SessionOptions>>,
}

impl FakeEngine {
    fn new(name: &'static str, log: &Heard, text: Result<&'static str, &'static str>) -> Self {
        Self {
            name,
            log: Arc::clone(log),
            text,
            loads: Mutex::default(),
            gate: None,
            refuse_session: false,
            crashes: false,
            partial: Mutex::default(),
        }
    }

    fn note(&self, what: &str) {
        self.log
            .lock()
            .unwrap()
            .push(format!("{} {what}", self.name));
    }
}

/// The handle the hybrid gets.
#[derive(Clone)]
struct Shared(Arc<FakeEngine>);

impl TranscriptionEngine for Shared {
    fn load(&self, models: Vec<ResolvedModel>) -> BoxFuture<Result<(), EngineError>> {
        let ids: Vec<_> = models.iter().map(|model| model.id.as_str()).collect();
        self.0.note(&format!("load {}", ids.join(",")));
        let failure = self.0.loads.lock().unwrap().pop_front();
        let gate = self.0.gate.clone();
        let crashes = self.0.crashes;
        Box::pin(async move {
            assert!(!crashes, "a load that breaks down on purpose");
            if let Some(gate) = gate {
                gate.notified().await;
            }
            failure.map_or(Ok(()), Err)
        })
    }

    fn create_session(
        &self,
        options: SessionOptions,
    ) -> Result<Arc<dyn EngineSession>, EngineError> {
        if self.0.refuse_session {
            return Err(EngineError::NotLoaded("the fake engine"));
        }
        self.0.note("session");
        *self.0.partial.lock().unwrap() = Some(options);
        Ok(Arc::new(self.clone()))
    }

    fn dispose(&self) -> BoxFuture<()> {
        self.0.note("dispose");
        Box::pin(async {})
    }
}

impl EngineSession for Shared {
    fn push(&self, pcm: &[i16]) {
        self.0.note(&format!("push {pcm:?}"));
    }

    fn finalize(&self) -> BoxFuture<Result<String, EngineError>> {
        self.0.note("finalize");
        let text = self.0.text;
        Box::pin(async move {
            text.map(str::to_owned)
                .map_err(|error| EngineError::Cloud(error.to_owned()))
        })
    }

    fn cancel(&self) {
        self.0.note("cancel");
    }

    fn drain(&self) -> BoxFuture<()> {
        self.0.note("drain");
        Box::pin(async {})
    }
}

struct Hybrid {
    engine: HybridEngine,
    log: Heard,
    live: Option<Arc<FakeEngine>>,
    refused: Heard,
    steps: Arc<Mutex<Vec<FinalizeStep>>>,
}

impl Hybrid {
    async fn new(live: Option<FakeEngine>, refine: Option<FakeEngine>, log: Heard) -> Self {
        let live = live.map(Arc::new);
        let slot = |engine: Arc<FakeEngine>, id: &str| HybridSlot {
            engine: Arc::new(Shared(engine)),
            model_id: Some(id.to_owned()),
        };
        let refused = Heard::default();
        let ids = Arc::clone(&refused);
        let engine = HybridEngine::new(
            live.clone().map(|engine| slot(engine, "live-model")),
            refine.map(|engine| slot(Arc::new(engine), "final-model")),
            Arc::new(move |id| ids.lock().unwrap().push(id.to_owned())),
        )
        .unwrap();
        let kind = DictationModelEngineKind::OfflineNemoTransducer;
        let _ = engine
            .load(vec![model("live-model", kind), model("final-model", kind)])
            .await;
        Self {
            engine,
            log,
            live,
            refused,
            steps: Arc::default(),
        }
    }

    fn session(&self) -> Arc<dyn EngineSession> {
        let steps = Arc::clone(&self.steps);
        let options = SessionOptions {
            on_partial: Arc::new(|_| {}),
            on_finalize_step: Arc::new(move |step| steps.lock().unwrap().push(step)),
        };
        self.engine.create_session(options).unwrap()
    }

    /// The live engine shows a text.
    fn show(&self, text: &str) {
        let options = self
            .live
            .as_ref()
            .unwrap()
            .partial
            .lock()
            .unwrap()
            .clone()
            .unwrap();
        (options.on_partial)(text.to_owned());
    }

    fn take_log(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().unwrap())
    }
}

fn load_failure(model_id: &str) -> EngineError {
    EngineError::ModelLoad {
        model_id: model_id.to_owned(),
        message: "refused".to_owned(),
    }
}

use FinalizeStep::{FinalDecode, FinalLoadWait, LiveFallback};

#[tokio::test(start_paused = true)]
async fn the_final_model_loads_at_the_first_press_and_gets_all_the_sound_at_the_end() {
    let log = Heard::default();
    let live = FakeEngine::new("live", &log, Ok("live text"));
    let refine = FakeEngine::new("final", &log, Ok("final text"));
    let hybrid = Hybrid::new(Some(live), Some(refine), log).await;
    assert_eq!(hybrid.take_log(), ["live load live-model"]);

    let session = hybrid.session();
    session.push(&[1, 2, 3]);
    session.push(&[4, 5]);
    assert_eq!(session.finalize().await.unwrap(), "final text");
    session.drain().await;
    let expected = [
        "live session",
        "final load final-model",
        "live push [1, 2, 3]",
        "live push [4, 5]",
        "final session",
        "final push [1, 2, 3]",
        "final push [4, 5]",
        "live cancel",
        "final finalize",
        "live drain",
        "final drain",
    ];
    assert_eq!(hybrid.take_log(), expected);
    assert_eq!(*hybrid.steps.lock().unwrap(), [FinalLoadWait, FinalDecode]);

    // The load is shared, and a cancelled session never makes a final one.
    let cancelled = hybrid.session();
    cancelled.cancel();
    cancelled.drain().await;
    assert_eq!(
        hybrid.take_log(),
        ["live session", "live cancel", "live drain"]
    );
}

#[tokio::test(start_paused = true)]
async fn a_final_model_that_is_not_ready_in_15_seconds_leaves_the_live_text() {
    let log = Heard::default();
    let live = FakeEngine::new("live", &log, Ok("live text"));
    let mut refine = FakeEngine::new("final", &log, Ok("final text"));
    let gate = Arc::new(tokio::sync::Notify::new());
    refine.gate = Some(Arc::clone(&gate));
    let hybrid = Hybrid::new(Some(live), Some(refine), log).await;
    let session = hybrid.session();
    let text = tokio::spawn(session.finalize());
    pass(14_999).await;
    assert_eq!(*hybrid.steps.lock().unwrap(), [FinalLoadWait]);
    pass(1).await;
    assert_eq!(text.await.unwrap().unwrap(), "live text");
    assert_eq!(*hybrid.steps.lock().unwrap(), [FinalLoadWait, LiveFallback]);

    // Letting go waits for the load, which would hand its model to an engine that has let go.
    hybrid.take_log();
    let dispose = tokio::spawn(hybrid.engine.dispose());
    settle().await;
    assert!(!dispose.is_finished());
    assert!(hybrid.take_log().is_empty());
    gate.notify_one();
    dispose.await.unwrap();
    assert_eq!(hybrid.take_log(), ["live dispose", "final dispose"]);
}

#[tokio::test(start_paused = true)]
async fn a_final_load_that_failed_is_named_and_tried_again_at_the_next_press() {
    let log = Heard::default();
    let live = FakeEngine::new("live", &log, Ok("live text"));
    let refine = FakeEngine::new("final", &log, Ok("final text"));
    refine
        .loads
        .lock()
        .unwrap()
        .push_back(load_failure("final-model"));
    let hybrid = Hybrid::new(Some(live), Some(refine), log).await;
    let first = hybrid.session();
    settle().await;
    assert_eq!(first.finalize().await.unwrap(), "live text");
    assert_eq!(*hybrid.refused.lock().unwrap(), ["final-model"]);
    let loads = |log: &[String]| {
        log.iter()
            .filter(|line| line.starts_with("final load"))
            .count()
    };
    assert_eq!(loads(&hybrid.take_log()), 1);

    assert_eq!(hybrid.session().finalize().await.unwrap(), "final text");
    assert_eq!(loads(&hybrid.take_log()), 1);
}

#[tokio::test(start_paused = true)]
async fn only_a_refused_live_model_is_named() {
    for (failure, named) in [
        (load_failure("live-model"), vec!["live-model"]),
        (EngineError::NoModel("sherpa-onnx streaming engine"), vec![]),
    ] {
        let log = Heard::default();
        let live = FakeEngine::new("live", &log, Ok("live text"));
        live.loads.lock().unwrap().push_back(failure.clone());
        live.loads.lock().unwrap().push_back(failure.clone());
        let hybrid = Hybrid::new(Some(live), None, log).await;
        assert_eq!(*hybrid.refused.lock().unwrap(), named);
        assert_eq!(hybrid.engine.load(Vec::new()).await.unwrap_err(), failure);
    }
}

#[tokio::test(start_paused = true)]
async fn with_no_live_engine_the_final_one_is_waited_for_and_its_failure_is_the_answer() {
    let log = Heard::default();
    let mut refine = FakeEngine::new("final", &log, Ok("final text"));
    let gate = Arc::new(tokio::sync::Notify::new());
    refine.gate = Some(Arc::clone(&gate));
    let hybrid = Hybrid::new(None, Some(refine), log).await;
    let text = tokio::spawn(hybrid.session().finalize());
    pass(30_000).await;
    assert!(!text.is_finished());
    gate.notify_one();
    assert_eq!(text.await.unwrap().unwrap(), "final text");

    let log = Heard::default();
    let refine = FakeEngine::new("final", &log, Ok("final text"));
    refine
        .loads
        .lock()
        .unwrap()
        .push_back(load_failure("final-model"));
    let hybrid = Hybrid::new(None, Some(refine), log).await;
    let error = hybrid.session().finalize().await.unwrap_err();
    assert_eq!(error, load_failure("final-model"));
}

#[tokio::test(start_paused = true)]
async fn a_final_session_that_cannot_start_leaves_a_whole_live_decode() {
    let log = Heard::default();
    let live = FakeEngine::new("live", &log, Ok("live text"));
    let mut refine = FakeEngine::new("final", &log, Ok("final text"));
    refine.refuse_session = true;
    let hybrid = Hybrid::new(Some(live), Some(refine), log).await;
    assert_eq!(hybrid.session().finalize().await.unwrap(), "live text");
    assert!(!hybrid.take_log().contains(&"live cancel".to_owned()));
}

#[tokio::test(start_paused = true)]
async fn a_failed_decode_leaves_the_last_text_shown() {
    for (has_final, live_text) in [(true, Ok("unused")), (false, Err("the live decode failed"))] {
        for (shown, expected) in [
            ("what the user saw", Ok("what the user saw")),
            (
                "  ",
                if has_final {
                    Err("no endpoint")
                } else {
                    Ok("  ")
                },
            ),
        ] {
            let log = Heard::default();
            let live = FakeEngine::new("live", &log, live_text);
            let refine = has_final.then(|| FakeEngine::new("final", &log, Err("no endpoint")));
            let hybrid = Hybrid::new(Some(live), refine, log).await;
            let session = hybrid.session();
            hybrid.show(shown);
            let text = session.finalize().await.map_err(|error| error.to_string());
            assert_eq!(text.as_deref().map_err(String::as_str), expected);
        }
    }
}

/// A hybrid of the real chunked and offline engines after its first live pass began. Each slot has a
/// library of its own, which tells their decodes apart.
struct LiveSlot {
    live: Arc<FakeLibrary>,
    live_texts: Sender<String>,
    refine: Arc<FakeLibrary>,
    final_texts: Sender<String>,
    session: Arc<dyn EngineSession>,
    heard: Heard,
}

async fn live_slot(has_final: bool) -> LiveSlot {
    let (live, live_texts) = fake_library();
    let (refine, final_texts) = fake_library();
    let slot = |engine: Arc<dyn TranscriptionEngine>, id: &str| HybridSlot {
        engine,
        model_id: Some(id.to_owned()),
    };
    let engine = HybridEngine::new(
        Some(slot(
            Arc::new(ChunkedOfflineEngine::new(live.clone(), "en")),
            "parakeet",
        )),
        has_final.then(|| {
            slot(
                Arc::new(OfflineEngine::new(refine.clone(), "en")),
                "whisper",
            )
        }),
        Arc::new(|_| {}),
    )
    .unwrap();
    let mut models = vec![model(
        "parakeet",
        DictationModelEngineKind::OfflineNemoTransducer,
    )];
    if has_final {
        models.push(model("whisper", DictationModelEngineKind::OfflineWhisper));
    }
    engine.load(models).await.unwrap();
    let (options, heard) = listening();
    let session = engine.create_session(options).unwrap();
    session.push(&[0; 1600]);
    pass(350).await;
    until(|| live.decodes() == [1600]).await;
    LiveSlot {
        live,
        live_texts,
        refine,
        final_texts,
        session,
        heard,
    }
}

#[tokio::test(start_paused = true)]
async fn a_release_decodes_once_more_and_drops_the_live_pass_it_left() {
    let slots = live_slot(true).await;
    let text = tokio::spawn(slots.session.finalize());
    until(|| slots.refine.decodes() == [1600]).await;
    slots
        .final_texts
        .send("the committed text".to_owned())
        .unwrap();
    assert_eq!(text.await.unwrap().unwrap(), "the committed text");

    // The worker lets go of the engine after this, so it has to reach the pass that still runs.
    let drain = tokio::spawn(slots.session.drain());
    settle().await;
    assert!(!drain.is_finished());
    slots
        .live_texts
        .send("the orphaned live pass".to_owned())
        .unwrap();
    until(|| drain.is_finished()).await;
    assert!(slots.heard.lock().unwrap().is_empty());

    pass(10_000).await;
    assert_eq!(
        (slots.live.decodes().len(), slots.refine.decodes().len()),
        (1, 1)
    );
}

#[tokio::test(start_paused = true)]
async fn a_final_decode_that_fails_leaves_the_last_live_text() {
    let slots = live_slot(true).await;
    slots
        .live_texts
        .send("the live hypothesis".to_owned())
        .unwrap();
    until(|| *slots.heard.lock().unwrap() == ["the live hypothesis"]).await;
    slots.final_texts.send("crash".to_owned()).unwrap();
    assert_eq!(
        slots.session.finalize().await.unwrap(),
        "the live hypothesis"
    );
    assert_eq!(slots.live.decodes().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn with_no_final_model_the_live_one_decodes_the_whole_sound_again() {
    let slots = live_slot(false).await;
    slots
        .live_texts
        .send("the live hypothesis".to_owned())
        .unwrap();
    until(|| slots.heard.lock().unwrap().len() == 1).await;
    slots.session.push(&[0; 320]);
    slots.live_texts.send("the whole text".to_owned()).unwrap();
    assert_eq!(slots.session.finalize().await.unwrap(), "the whole text");
    assert_eq!(slots.live.decodes(), [1600, 1920]);
    assert_eq!(slots.live.asked.lock().unwrap().most_running, 1);
}

#[test]
fn a_hybrid_needs_an_engine() {
    let error = HybridEngine::new(None, None, Arc::new(|_| {}))
        .err()
        .unwrap();
    assert_eq!(
        error.to_string(),
        "Hybrid engine requires at least a live or a final engine"
    );
}

struct EchoCloud;

impl CloudHttp for EchoCloud {
    fn post(&self, request: CloudRequest) -> BoxFuture<Result<CloudAnswer, String>> {
        let body = json!({ "text": format!("{} at {}", request.model, request.url) }).to_string();
        Box::pin(async move { Ok(CloudAnswer { status: 200, body }) })
    }
}

#[tokio::test(start_paused = true)]
async fn a_selection_becomes_the_engines_it_names() {
    let computer = serde_json::from_value(json!({
        "cpuModel": "", "cpuCores": 8, "totalRamGb": 16, "hasAvx2": false, "gpu": "none", "platform": "linux", "arch": "x64"
    }))
    .unwrap();
    let remote = json!({ "url": "https://speech.example/v1", "model": "m" });
    for (config, decodes_live_in_chunks, text) in [
        (json!({ "mode": "accurate" }), false, "offline"),
        (
            json!({ "mode": "custom", "liveModelId": "whisper-tiny-en", "modelId": "none" }),
            true,
            "offline",
        ),
        (
            json!({ "engineMode": "remote", "remote": remote }),
            false,
            "m at https://speech.example/v1",
        ),
    ] {
        let config = serde_json::from_value(config).unwrap();
        let selected = select_engine(&computer, &config);
        let (library, texts) = fake_library();
        let parts = EngineParts {
            library: library.clone(),
            cloud: Arc::new(EchoCloud),
        };
        let engine =
            build_engine(&selected, config.remote.as_ref(), &parts, Arc::new(|_| {})).unwrap();
        let models = selected
            .models
            .iter()
            .map(|found| model(found.id, found.engine_kind))
            .collect();
        engine.load(models).await.unwrap();
        let session = engine.create_session(listening().0).unwrap();
        session.push(&[0; 320]);
        let streams = library
            .asked
            .lock()
            .unwrap()
            .calls
            .contains(&"stream".to_owned());
        assert_eq!(streams, !decodes_live_in_chunks);
        texts.send("offline".to_owned()).unwrap();
        assert_eq!(session.finalize().await.unwrap(), text);
    }
}

#[tokio::test(start_paused = true)]
async fn an_engine_let_go_of_takes_no_new_session() {
    let (library, _texts) = fake_library();
    let cases: [(Box<dyn TranscriptionEngine>, DictationModelEngineKind, &str); 2] = [
        (
            Box::new(OnlineEngine::new(library.clone(), "en")),
            DictationModelEngineKind::OnlineTransducer,
            "sherpa-onnx streaming engine not loaded",
        ),
        (
            Box::new(OfflineEngine::new(library, "en")),
            DictationModelEngineKind::OfflineWhisper,
            "Offline engine not loaded",
        ),
    ];
    for (engine, kind, refusal) in cases {
        engine.load(vec![model("m", kind)]).await.unwrap();
        let running = engine.create_session(listening().0).unwrap();
        running.drain().await;
        engine.dispose().await;
        let error = engine.create_session(listening().0).err().unwrap();
        assert_eq!(error.to_string(), refusal);
    }
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_cloud_session_sends_nothing() {
    let engine = kangentic_transcription::engines::CloudEngine::new(
        Arc::new(EchoCloud),
        serde_json::from_value(json!({ "url": "https://speech.example/v1", "model": "m" }))
            .unwrap(),
    );
    engine.load(Vec::new()).await.unwrap();
    let session = engine.create_session(listening().0).unwrap();
    session.push(&[0; 320]);
    session.cancel();
    session.drain().await;
    assert_eq!(session.finalize().await.unwrap(), "");
    engine.dispose().await;
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_stub_session_says_nothing() {
    StubEngine.load(Vec::new()).await.unwrap();
    let (options, heard) = listening();
    let session = StubEngine.create_session(options).unwrap();
    session.push(&[0; 320]);
    session.cancel();
    pass(5000).await;
    session.drain().await;
    StubEngine.dispose().await;
    assert!(heard.lock().unwrap().is_empty());
}

#[test]
fn each_step_of_a_finalize_is_reported_by_the_name_it_is_sent_under() {
    for (step, name) in [
        (FinalizeStep::Decode, "decode"),
        (FinalLoadWait, "final_load_wait"),
        (FinalDecode, "final_decode"),
        (LiveFallback, "live_fallback"),
    ] {
        assert_eq!(step.as_str(), name);
        assert_eq!(serde_json::to_value(step).unwrap(), json!(name));
    }
}

#[tokio::test(start_paused = true)]
async fn a_cancel_after_the_release_reaches_the_final_session() {
    let log = Heard::default();
    let live = FakeEngine::new("live", &log, Ok("live text"));
    let refine = FakeEngine::new("final", &log, Ok("final text"));
    let hybrid = Hybrid::new(Some(live), Some(refine), log).await;
    let session = hybrid.session();
    session.finalize().await.unwrap();
    hybrid.take_log();
    session.cancel();
    assert_eq!(hybrid.take_log(), ["live cancel", "final cancel"]);
}

#[tokio::test(start_paused = true)]
async fn a_live_engine_that_takes_no_session_ends_the_press() {
    let log = Heard::default();
    let mut live = FakeEngine::new("live", &log, Ok("live text"));
    live.refuse_session = true;
    let hybrid = Hybrid::new(Some(live), None, log).await;
    let error = hybrid.engine.create_session(listening().0).err().unwrap();
    assert_eq!(error, EngineError::NotLoaded("the fake engine"));
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_loaded_no_final_model_is_let_go_of_at_once() {
    let log = Heard::default();
    let live = FakeEngine::new("live", &log, Ok("live text"));
    let refine = FakeEngine::new("final", &log, Ok("final text"));
    let hybrid = Hybrid::new(Some(live), Some(refine), log).await;
    hybrid.take_log();
    hybrid.engine.dispose().await;
    assert_eq!(hybrid.take_log(), ["live dispose", "final dispose"]);
}

#[tokio::test(start_paused = true)]
async fn a_final_load_that_breaks_down_is_an_error_and_not_a_wait_for_ever() {
    let log = Heard::default();
    let mut refine = FakeEngine::new("final", &log, Ok("final text"));
    refine.crashes = true;
    let hybrid = Hybrid::new(None, Some(refine), log).await;
    let error = hybrid.session().finalize().await.unwrap_err();
    assert_eq!(error, EngineError::FinalNotStarted);
}

#[tokio::test]
async fn a_selection_that_names_no_engine_is_refused() {
    let computer = serde_json::from_value(json!({
        "cpuModel": "", "cpuCores": 8, "totalRamGb": 16, "hasAvx2": false, "gpu": "none", "platform": "linux", "arch": "x64"
    }))
    .unwrap();
    let config = serde_json::from_value(json!({ "mode": "accurate" })).unwrap();
    let mut selected = select_engine(&computer, &config);
    selected.live_model_id = None;
    selected.final_model_id = None;
    let (library, _texts) = fake_library();
    let parts = EngineParts {
        library,
        cloud: Arc::new(EchoCloud),
    };
    let built = build_engine(&selected, None, &parts, Arc::new(|_| {}));
    assert_eq!(built.err(), Some(EngineError::NoSlots));
}
