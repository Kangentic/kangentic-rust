//! The dictation of `fixtures/record/small.ts`. What it asks through a trait that is `Send` finds the app of the list
//! that runs by itself, because [`FakeApp`] is not.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_automations::turn_end::turn_app::{PasteOptions, TerminalPaste};
use kangentic_shared_types::{
    Bytes, DictationAudioChunk, DictationConfig, DictationInfo, DictationStartOptions,
    DictationStartResult, Number,
};
use kangentic_transcription::owners::{DictationSessions, DictationWindow};
use kangentic_transcription::service::ServiceEvent;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, replay};
use super::world::{FakeApp, World};
use super::{now, typed};
use crate::app::{Failure, Reports};
use crate::transcription::{
    DictatedInput, DictationText, MicrophoneAccess, Transcriber, TranscriptionMessages,
    TranscriptionParts, format_hold_trace_line,
};
use kangentic_port_fixtures::Log;

type Listener = Box<dyn Fn(ServiceEvent) + Send + Sync>;
type Left = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Running {
    app: Option<Rc<FakeApp>>,
    listener: Option<Rc<Listener>>,
    /// What each page tells when it goes.
    leaving: Vec<(u32, Rc<Left>)>,
}

thread_local! {
    static RUNNING: RefCell<Running> = RefCell::default();
}

fn fake() -> Rc<FakeApp> {
    RUNNING.with_borrow(|running| running.app.clone().unwrap())
}

struct FakeService;

impl DictationSessions for FakeService {
    fn is_active(&self, dictation_session_id: &str) -> bool {
        fake().quiet("active", dictation_session_id).unwrap_or(true)
    }

    fn cancel(&self, dictation_session_id: &str) {
        fake().tell("cancel", json!([dictation_session_id]))
    }
}

impl Transcriber for FakeService {
    fn listen(&self, listener: Listener) {
        RUNNING.with_borrow_mut(|running| running.listener = Some(Rc::new(listener)));
    }

    fn start(
        &self,
        options: DictationStartOptions,
    ) -> LocalBoxFuture<'_, Result<DictationStartResult, Failure>> {
        let started = fake().later("start", json!([options]));
        Box::pin(async move { Ok(typed(started.await?)) })
    }

    fn finalize<'a>(
        &'a self,
        dictation_session_id: &'a str,
        expected_frames: Option<u64>,
    ) -> LocalBoxFuture<'a, Result<String, Failure>> {
        let text = fake().later("finalize", json!([dictation_session_id, expected_frames]));
        Box::pin(async move { Ok(typed(text.await?)) })
    }

    fn info<'a>(&'a self, config: &'a DictationConfig) -> LocalBoxFuture<'a, DictationInfo> {
        let info = fake().later("info", json!([config]));
        Box::pin(async move { typed(info.await.unwrap()) })
    }

    fn download_model<'a>(
        &'a self,
        config: &'a DictationConfig,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        let done = fake().later("download", json!([config]));
        Box::pin(async move { done.await.map(drop) })
    }

    fn prewarm(&self, config: Option<DictationConfig>) -> LocalBoxFuture<'static, ()> {
        let ready = fake().later("prewarm", json!([config]));
        Box::pin(async move { drop(ready.await) })
    }

    fn ingest(&self, dictation_session_id: &str, pcm: Vec<i16>) {
        fake().tell("ingest", json!([dictation_session_id, pcm]))
    }
}

#[derive(Clone, PartialEq)]
struct Page(u32);

impl DictationWindow for Page {
    type Message = DictationText;

    fn is_gone(&self) -> bool {
        false
    }

    fn send(&self, message: DictationText) {
        let (channel, id, text) = match message {
            DictationText::Partial {
                dictation_session_id,
                text,
            } => ("transcribe:partial", dictation_session_id, text),
            DictationText::Final {
                dictation_session_id,
                text,
            } => ("transcribe:final", dictation_session_id, text),
        };
        fake()
            .bench
            .log(json!(["to-page", self.0, channel, id, text]));
    }

    fn on_left(&self, left: Left) {
        RUNNING.with_borrow_mut(|running| running.leaving.push((self.0, Rc::new(left))));
    }
}

impl DictatedInput for FakeApp {
    fn write(&self, session_id: &str, data: &str) {
        self.tell("write", json!([session_id, data, "user"]))
    }

    fn prompt_end_keys(&self, session_id: &str) -> String {
        self.quiet("end-keys", session_id).unwrap_or_default()
    }
}

impl TerminalPaste for FakeApp {
    fn submit(
        &self,
        session_id: &str,
        content: &str,
        options: PasteOptions,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let origin = if options.is_from_person {
            "person"
        } else {
            "kangentic"
        };
        let told = json!({ "source": options.source, "origin": origin });
        let sent = self.later("submit", json!([session_id, content, told]));
        Box::pin(async move { sent.await.map(drop) })
    }
}

impl MicrophoneAccess for FakeApp {
    fn status(&self) -> String {
        self.tell("microphone", json!([]))
    }

    fn ask(&self) -> LocalBoxFuture<'static, Result<bool, Failure>> {
        let asked = self.later("ask-for", json!(["microphone"]));
        Box::pin(async move { Ok(typed(asked.await?)) })
    }
}

type App = Rc<TranscriptionMessages<Page>>;

fn app(bench: &Rc<Bench>, world: World) -> App {
    let fake = FakeApp::new(bench, world);
    RUNNING.set(Running {
        app: Some(fake.clone()),
        ..Running::default()
    });
    let platform: Option<String> = fake.quiet("platform", "");
    Rc::new(TranscriptionMessages::new(TranscriptionParts {
        service: Arc::new(FakeService),
        input: fake.clone(),
        terminal: fake.clone(),
        microphone: fake,
        model_progress: Arc::new(|progress| {
            self::fake().tell("broadcast", json!(["transcribe:modelProgress", progress]))
        }),
        background: bench.clone(),
        platform: match platform.as_deref() {
            Some("darwin") => Platform::MacOs,
            Some("linux") => Platform::Linux,
            _ => Platform::Windows,
        },
    }))
}

fn heard(values: &Values<'_>) {
    let (dictation_session_id, text) = (|| values.text(1), || values.text(2));
    let event = match values.text(0).as_str() {
        "partial" => ServiceEvent::Partial {
            dictation_session_id: dictation_session_id(),
            text: text(),
        },
        "final" => ServiceEvent::Final {
            dictation_session_id: dictation_session_id(),
            text: text(),
        },
        "model-progress" => ServiceEvent::ModelProgress(values.get(1)),
        other => panic!("no event {other}"),
    };
    let listener = RUNNING.with_borrow(|running| running.listener.clone().unwrap());
    listener(event);
}

/// What a page sent with its message: the arguments of the call from `first` on.
struct Sent<'a> {
    values: &'a Values<'a>,
    first: usize,
}

impl Sent<'_> {
    fn get<T: DeserializeOwned>(&self, index: usize) -> T {
        self.values.get(self.first + index)
    }

    fn text(&self, index: usize) -> String {
        self.get(index)
    }
}

fn send(app: &App, page: u32, channel: &str, values: &Sent<'_>) -> Answer {
    let app = app.clone();
    match channel {
        "transcribe:start" => {
            let options = values.get(0);
            Answer::later(async move { Ok(json!(app.start(&Page(page), options).await?)) })
        }
        "transcribe:stop" => {
            let (id, expected_frames) = (values.text(0), values.get(1));
            Answer::later(async move { Ok(json!(app.stop(&id, expected_frames).await?)) })
        }
        "transcribe:cancel" => {
            app.cancel(&values.text(0));
            Answer::Nothing
        }
        "transcribe:getInfo" => {
            let config: DictationConfig = values.get(0);
            Answer::later(async move { Ok(json!(app.info(&config).await)) })
        }
        "transcribe:downloadModel" => {
            let config: DictationConfig = values.get(0);
            Answer::later(async move { Ok(json!(app.download_model(&config).await?)) })
        }
        "transcribe:prewarm" => {
            app.prewarm(values.get(0));
            Answer::Nothing
        }
        "transcribe:requestMic" => {
            Answer::later(async move { Ok(json!(app.request_microphone().await)) })
        }
        "transcribe:holdTrace" => {
            if let Some(line) = format_hold_trace_line(&values.get(0)) {
                fake().bench.log(json!(["warn", line]));
            }
            Answer::Nothing
        }
        "transcribe:liveWrite" => {
            app.live_write(&values.text(0), &values.text(1));
            Answer::Nothing
        }
        "transcribe:commit" => now(app.commit(&values.text(0), &values.text(1))),
        "transcribe:submit" => {
            let (id, text) = (values.text(0), values.text(1));
            // What is no number deletes nothing.
            let erase_count = values.get::<Value>(2).as_f64().map(Number::new);
            Answer::later(async move { Ok(json!(app.submit(&id, &text, erase_count).await?)) })
        }
        other => panic!("nothing listens to {other}"),
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    match method {
        "send" => return send(app, 1, &values.text(0), &Sent { values, first: 1 }),
        "from" => {
            let page: Value = values.get(0);
            let page = u32::try_from(page["id"].as_u64().unwrap()).unwrap();
            return send(app, page, &values.text(1), &Sent { values, first: 2 });
        }
        "leave" => {
            let page: u32 = values.get(0);
            let leaving = RUNNING.with_borrow(|running| running.leaving.clone());
            for (_, left) in leaving.iter().filter(|(id, _)| *id == page) {
                left();
            }
        }
        "heard" => heard(values),
        "sound" => {
            let chunk = DictationAudioChunk {
                dictation_session_id: values.text(0),
                seq: Number::from(1u32),
                pcm: Bytes(values.get(1)),
            };
            if let Err(error) = app.audio_chunk(&chunk) {
                // The crate that connects the messages reports what fails, as `onReported` does.
                let tags = [("channel", "transcribe:audioChunk"), ("kind", "listener")];
                fake().report("ipc_handler", &*error, &tags, &[]);
            }
        }
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

#[test]
fn gives_each_window_its_own_dictation_and_types_the_text() {
    replay("dictation", app, call);
}

/// The trace of a hold is what a report about push to talk has to go on. `transcription.ts` warns with its line, and
/// with nothing for a phase it does not know.
#[test]
fn a_hold_that_a_page_traces_reaches_the_log() {
    let log = Log::listen();
    let bench = Bench::new();
    let app = app(&bench, typed(json!({})));
    app.hold_trace(&json!({ "phase": "end" }));
    app.hold_trace(&json!({ "phase": "nonsense" }));
    assert_eq!(
        log.assert_says(&["WARN", "[dictation-hold] end"], &["nonsense"]),
        1
    );
}
