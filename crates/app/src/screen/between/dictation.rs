//! Dictation of the window: what the key, the chip and the mouse buttons ask the core.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::*;
use kangentic_ui_app::Frame;
use kangentic_ui_app::browser_page::BrowserPage;
use kangentic_ui_changes_list::dictation::WindowDictation as WindowDictationOf;
use kangentic_ui_hooks::dictation::audio_capture::BrowserMicrophone;
use kangentic_ui_hooks::dictation::use_dictation::{DictationCore, DictationPage, HearsText};
use kangentic_ui_hooks::dictation::use_dictation_chip_position::ChipPositionPage;
use kangentic_ui_hooks::input::use_keybinding::Shortcuts;
use kangentic_ui_pop_out::read_descriptor::is_pop_out_window;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::window::Answer;
use kangentic_ui_utils_board::dictation::dictation_sink::DictationTerminal;
use kangentic_ui_utils_board::dictation::dictation_target::resolve_dictation_target;
use kangentic_ui_window_manager::terminal::browser::BrowserWindow;
use kangentic_window_api::messages::{browser, dictation as messages};

use crate::screen::app::App;

struct CoreDictation(Frame);

/// The original hands its start options over as the settings they are a part of.
fn as_settings(options: &DictationStartOptions) -> Option<DictationConfig> {
    let options = serde_json::to_value(options).ok()?;
    serde_json::from_value(options).ok()
}

impl DictationTerminal for CoreDictation {
    fn live_write(&self, session_id: &str, text: &str) {
        drop(self.0.ask(messages::LiveWrite {
            session_id: session_id.to_owned(),
            payload: text.to_owned(),
        }));
    }

    fn submit(&self, session_id: &str, text: &str, erase_count: usize) -> Answer<()> {
        let answer = self.0.ask(messages::Submit {
            session_id: session_id.to_owned(),
            text: text.to_owned(),
            erase_count: Number::from(i32::try_from(erase_count).unwrap_or(i32::MAX)),
        });
        Box::pin(async move { answer.await.map(|_| ()) })
    }
}

impl DictationCore for CoreDictation {
    fn request_mic(&self) -> Answer<DictationMicPermission> {
        Box::pin(self.0.ask(messages::RequestMic {}))
    }

    fn start(&self, options: &DictationStartOptions) -> Answer<DictationStartOutcome> {
        let options = options.clone();
        Box::pin(self.0.ask(messages::Start { options }))
    }

    fn cancel(&self, dictation_session_id: &str) -> Answer<()> {
        let dictation_session_id = dictation_session_id.to_owned();
        Box::pin(self.0.ask(messages::Cancel {
            dictation_session_id,
        }))
    }

    fn stop(&self, dictation_session_id: &str, frames_sent: u32) -> Answer<String> {
        Box::pin(self.0.ask(messages::Stop {
            dictation_session_id: dictation_session_id.to_owned(),
            expected_frames: Some(Number::from(frames_sent)),
        }))
    }

    fn commit(&self, session_id: &str, text: &str) -> Answer<()> {
        let answer = self.0.ask(messages::Commit {
            session_id: session_id.to_owned(),
            text: text.to_owned(),
        });
        Box::pin(async move { answer.await.map(|_| ()) })
    }

    fn send_audio_chunk(&self, chunk: DictationAudioChunk) {
        drop(self.0.ask(messages::SendAudioChunk { chunk }));
    }

    fn hold_trace(&self, trace: DictationHoldTrace) {
        drop(self.0.ask(messages::HoldTrace { trace }));
    }

    fn prewarm(&self, options: Option<&DictationStartOptions>) {
        let config = options.and_then(as_settings);
        drop(self.0.ask(messages::Prewarm { config }));
    }

    fn on_partial(&self, run: HearsText) -> Subscription {
        self.0
            .hear(move |push: messages::OnPartial| run(&push.dictation_session_id, &push.text))
    }

    fn on_final(&self, run: HearsText) -> Subscription {
        self.0
            .hear(move |push: messages::OnFinal| run(&push.dictation_session_id, &push.text))
    }

    fn on_model_progress(&self, run: Rc<dyn Fn(&DictationModelProgress)>) -> Subscription {
        self.0
            .hear(move |push: messages::OnModelProgress| run(&push.progress))
    }

    fn on_window_blur(&self, run: Rc<dyn Fn()>) -> Subscription {
        self.0.hear(move |_: messages::OnWindowBlur| run())
    }

    fn on_guest_mouse_button(&self, run: Rc<dyn Fn(&GuestMouseButtonEvent)>) -> Subscription {
        self.0
            .hear(move |push: browser::OnGuestMouseButton| run(&push.event))
    }
}

/// What dictation works on, for every window's component of it.
pub fn provide_dictation(app: &App, shortcuts: Shortcuts) {
    let place = Rc::clone(&app.around);
    let last_focused = Rc::clone(&app.terminals.last_focused);
    let state = app.stores.dictation.clone();
    // A window stays what it was opened as.
    let is_pop_out = is_pop_out_window(&*app.stores.window.parts.pop_out);
    use_context_provider(|| DictationPage {
        page: BrowserPage,
        core: Rc::new(CoreDictation(app.frame.clone())),
        microphone: Rc::new(BrowserMicrophone),
        timers: Rc::clone(&app.windows.timers),
        spawner: Rc::clone(&app.stores.window.parts.spawn),
        shortcuts,
        dictation: state.clone(),
        resolve_target: Rc::new(move || {
            place.with_view(|view| {
                resolve_dictation_target(&BrowserPage, view, &last_focused, is_pop_out)
            })
        }),
        panes: Rc::new(app.targets.clone()),
        pages: Rc::clone(&app.page_backs),
        actions: app.dictation.clone(),
        is_pop_out_window: is_pop_out,
    });
    use_context_provider(|| ChipPositionPage {
        page: BrowserPage,
        terminals: app.terminals.anchors.clone(),
        frames: Rc::new(BrowserWindow),
        dictation: state,
    });
}

/// `WindowDictation`
#[component]
pub fn WindowDictation() -> Element {
    rsx! {
        WindowDictationOf::<BrowserPage> {}
    }
}
