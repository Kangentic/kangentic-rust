//! Push-to-talk: hold a key or a mouse button, speak, and the words are typed where the focus is.
//!
//! The root makes one [`DictationPage`] and gives it as a context, and one component calls [`use_dictation`].
//! What else acts on a dictation, such as the chip's buttons, goes through [`DictationActions`].

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::LazyLock;

use crate::dictation::dictation_hold::{Press, PressState, decide_press, hold_end_from_pointer};
use dioxus::core::{queue_effect, use_hook};
use dioxus::prelude::use_context;
use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_content::keybindings::registry::is_mouse_combo;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    DictationAudioChunk, DictationEngineMode, DictationHoldEndReason, DictationHoldTrace,
    DictationHoldTracePhase, DictationHoldTraceTargetKind, DictationMicPermission,
    DictationModelProgress, DictationModelProgressStatus, DictationStartOptions,
    DictationStartOutcome, GuestMouseButtonEvent, GuestMouseButtonEventButton,
    GuestMouseButtonEventPhase, Number, OrUnknown,
};
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::dictation::{
    AnchorRect, DictationRefusal, DictationState, DictationStatus, DictationTarget as ShownTarget,
    DictationTargetKind, Element as ShownElement, GuestAnchor,
};
use kangentic_ui_stores::{Shared, Store, Subscription};
use kangentic_ui_utils_board::browser::browser_navigation_registry::{
    BrowserNavigationTarget, BrowserNavigationTargets,
};
use kangentic_ui_utils_board::dictation::dictation_sink::{
    DictationSink, DictationTerminal, GuestAnchor as GuestText, SinkParts, create_dictation_sink,
};
use kangentic_ui_utils_board::dictation::dictation_target::DictationTarget;
use kangentic_ui_utils_board::dictation::guest_text_target::{
    GuestFieldProbe, GuestFieldRect, GuestFieldRefusal, probe_guest_field,
};
use kangentic_ui_utils_board::dictation::text_target::may_auto_submit;
use kangentic_ui_utils_board::input::keybindings::{
    ComboEvent, is_mouse_combo_button, matches_combo,
};
use kangentic_ui_utils_board::page::{GuestView, Page, Spawn};
use kangentic_ui_utils_text::input::page_back_registry::PageBacks;
use kangentic_ui_utils_text::input::push_to_talk_buttons::{
    NavigationMouseButton, PUSH_TO_TALK_ACTION_ID, push_to_talk_combo, push_to_talk_mouse_buttons,
};
use kangentic_ui_utils_text::page::{TimerId, Timers};
use regex::Regex;

use crate::dictation::audio_capture::Microphone;
use crate::input::use_keybinding::{Keybinding, KeybindingOptions, Shortcuts};
use crate::input::{Handler, InputEvent, InputKind, InputTarget};
use crate::ipc_error::{pattern, rejection_message};
use crate::reactive::{Effect, use_store};
use crate::window::{Answer, later};

/// A mouse button held shorter than this is a click: one step back or forward, and no dictation.
const NAVIGATION_TAP_MS: f64 = 200.0;
/// How long the chip says that a dictation was turned away.
const BUSY_NOTICE_MS: f64 = 1600.0;
/// A changed setting loads its model after this.
const PREWARM_DELAY_MS: f64 = 300.0;
const RELEASE_BUFFER_MS: f64 = 250.0;

/// Said alone, each of these throws the dictation away.
const CLEAR_PHRASES: [&str; 4] = ["scratch that", "clear that", "start over", "clear"];

static LINE_BREAKS: LazyLock<Regex> = LazyLock::new(|| pattern(r"[\r\n]+"));
/// A small letter, a letter with no case, or the punctuation of a model that writes it.
static KEEPS_ITS_CASE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"[\p{Ll}\p{Lo}.,!?;:\x{3001}\x{3002}\x{FF01}\x{FF0C}\x{FF1A}\x{FF1B}\x{FF1F}]")
});
static FIRST_LETTER: LazyLock<Regex> = LazyLock::new(|| pattern(r"\p{L}"));

fn is_clear_command(text: &str) -> bool {
    let lower = js::trim(text).to_lowercase();
    let phrase = js::trim(lower.trim_end_matches(['.', ',', '!', '?']));
    CLEAR_PHRASES.contains(&phrase)
}

/// On one line, so that no part of it presses Enter.
fn on_one_line(text: &str) -> String {
    LINE_BREAKS.replace_all(text, " ").into_owned()
}

/// Writes the text of a model that knows only capitals like a sentence. Any other text stays as it is.
#[must_use]
pub fn to_preview_case(text: &str) -> String {
    if KEEPS_ITS_CASE.is_match(text) {
        return text.to_owned();
    }
    let lower = text.to_lowercase();
    let capital = FIRST_LETTER.replace(&lower, |found: &regex::Captures<'_>| {
        found[0].to_uppercase()
    });
    capital.into_owned()
}

/// Called with a dictation's id and its text.
pub type HearsText = Rc<dyn Fn(&str, &str)>;

/// `window.electronAPI.dictation`, and the mouse buttons over a Browser pane. A call is started by the call, not
/// by the first poll.
pub trait DictationCore: DictationTerminal {
    fn request_mic(&self) -> Answer<DictationMicPermission>;
    fn start(&self, options: &DictationStartOptions) -> Answer<DictationStartOutcome>;
    fn cancel(&self, dictation_session_id: &str) -> Answer<()>;
    /// `frames_sent` says how much sound has to arrive before the text is made.
    fn stop(&self, dictation_session_id: &str, frames_sent: u32) -> Answer<String>;
    fn commit(&self, session_id: &str, text: &str) -> Answer<()>;
    fn send_audio_chunk(&self, chunk: DictationAudioChunk);
    fn hold_trace(&self, trace: DictationHoldTrace);
    /// Loads the models ahead. `None` lets them go.
    fn prewarm(&self, options: Option<&DictationStartOptions>);
    /// Calls `run` with a dictation's id and its text so far.
    fn on_partial(&self, run: HearsText) -> Subscription;
    fn on_final(&self, run: HearsText) -> Subscription;
    fn on_model_progress(&self, run: Rc<dyn Fn(&DictationModelProgress)>) -> Subscription;
    /// The window of the operating system lost the focus. The page's own `blur` also comes when a click goes
    /// into a Browser pane.
    fn on_window_blur(&self, run: Rc<dyn Fn()>) -> Subscription;
    /// `browser.onGuestMouseButton`
    fn on_guest_mouse_button(&self, run: Rc<dyn Fn(&GuestMouseButtonEvent)>) -> Subscription;
}

/// The page, with Browser panes in it.
pub trait DictationPlace: Page<Element: GuestView> + Clone + 'static {}
impl<P: Page<Element: GuestView> + Clone + 'static> DictationPlace for P {}

/// Finds where the text goes: `ui-utils-board`'s `resolve_dictation_target`.
pub type ResolveTarget<PageElement> = Rc<dyn Fn() -> Option<DictationTarget<PageElement>>>;

/// What dictation works on. The root makes one and gives it as a context.
#[derive(Clone)]
pub struct DictationPage<P: DictationPlace> {
    pub page: P,
    pub core: Rc<dyn DictationCore>,
    pub microphone: Rc<dyn Microphone>,
    pub timers: Rc<dyn Timers>,
    /// Work goes on when the screen that started it goes away.
    pub spawner: Rc<dyn Spawn>,
    pub shortcuts: Shortcuts,
    pub dictation: Store<DictationState>,
    pub resolve_target: ResolveTarget<P::Element>,
    pub panes: Rc<BrowserNavigationTargets>,
    pub pages: Rc<PageBacks>,
    pub actions: DictationActions<P>,
    /// Only the main window loads the models ahead.
    pub is_pop_out_window: bool,
}

/// What the chip's buttons and a Browser pane do with the dictation of this window: `dictationPopupActions`.
/// Without one they do nothing.
pub struct DictationActions<P: DictationPlace>(Rc<RefCell<Option<Dictation<P>>>>);

impl<P: DictationPlace> Clone for DictationActions<P> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<P: DictationPlace> Default for DictationActions<P> {
    fn default() -> Self {
        Self(Rc::default())
    }
}

impl<P: DictationPlace> DictationActions<P> {
    fn dictation(&self) -> Option<Dictation<P>> {
        self.0.borrow().clone()
    }

    fn run(&self, action: impl FnOnce(&Dictation<P>)) {
        if let Some(dictation) = self.dictation() {
            action(&dictation);
        }
    }

    /// Sends the text that is there.
    pub fn commit(&self) {
        self.run(Dictation::commit_final);
    }

    /// Takes the typed text back and ends the dictation.
    pub fn clear(&self) {
        self.run(|dictation| dictation.go_on(dictation.clear_dictation()));
    }

    pub fn cancel(&self) {
        self.run(|dictation| dictation.go_on(dictation.cancel_dictation()));
    }

    /// Hands a dictation that records to this field. What it typed elsewhere is taken back.
    pub fn move_to_input(&self, element: P::Element) {
        self.run(|dictation| dictation.move_to_input(element));
    }

    /// Takes a dictation that records off this field, which is about to go. It writes nowhere until
    /// [`Self::move_to_input`] names another one. False when it did not write here.
    pub fn detach_input(&self, element: &P::Element) -> bool {
        self.dictation()
            .is_some_and(|dictation| dictation.detach_input(element))
    }
}

/// The settings dictation reads.
struct Settings {
    enabled: bool,
    options: DictationStartOptions,
    auto_submit: bool,
    release_buffer_ms: f64,
}

impl Settings {
    fn read(config: &ConfigState) -> Self {
        let own = config.global_config.dictation.clone().unwrap_or_default();
        Self {
            enabled: own.enabled.unwrap_or(false),
            options: DictationStartOptions {
                engine_mode: own
                    .engine_mode
                    .unwrap_or(OrUnknown::Known(DictationEngineMode::Auto)),
                model_id: Some(own.model_id.flatten()),
                live_model_id: Some(own.live_model_id.flatten()),
                mode: own.mode,
                language: own.language.unwrap_or_else(|| "en".to_owned()),
            },
            auto_submit: own.auto_submit.unwrap_or(true),
            release_buffer_ms: own.release_buffer_ms.map_or(RELEASE_BUFFER_MS, Number::get),
        }
    }
}

/// What the listeners depend on: whether dictation is on, and its keys.
type Bound = (bool, String);

/// What runs as long as the hook does. They end in this order.
struct Effects {
    model_progress: Effect<bool>,
    prewarm: Effect<Option<(bool, DictationStartOptions)>>,
    press: Keybinding,
    guest_buttons: Effect<Bound>,
    window_blur: Effect<bool>,
    release: Effect<Bound>,
    mouse: Effect<Bound>,
    off: Effect<bool>,
}

struct Inner<P: DictationPlace> {
    page: DictationPage<P>,
    effects: RefCell<Option<Rc<Effects>>>,
    /// Whether the key is held.
    is_active: Cell<bool>,
    /// From the release until the text has gone out. A press in between is refused.
    is_finalizing: Cell<bool>,
    /// Counts the starts. One that a newer one overtook backs out, and touches only what it made.
    generation: Cell<u32>,
    /// Hears the text of this dictation.
    heard: RefCell<Vec<Subscription>>,
    capture: RefCell<Option<Subscription>>,
    /// Where the text goes. It is found once, at the press.
    sink: RefCell<Option<Rc<DictationSink<P>>>>,
    frames_sent: Rc<Cell<u32>>,
    /// Whether this dictation's model writes only capitals.
    is_sentence_case: Cell<bool>,
    /// The terminals a text is being sent to. Another text would land in the middle of it.
    submitting: Rc<RefCell<HashSet<String>>>,
    hold_started_at: Cell<Option<f64>>,
    /// When the press came, by the clock of the page's events.
    pressed_at: Cell<Option<f64>>,
    /// When a press over a Browser pane came, by the clock of the main process.
    guest_pressed_at: Cell<Option<f64>>,
    /// False while a mouse button can still turn out to be a click. The chip is hidden until then.
    is_tap_window_over: Cell<bool>,
    tap_timer: Cell<Option<TimerId>>,
}

/// The dictation of one window. A clone is the same one.
pub struct Dictation<P: DictationPlace>(Rc<Inner<P>>);

impl<P: DictationPlace> Clone for Dictation<P> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

/// What is left to do once the main process has answered. `None` when all is done.
type Rest = Option<LocalBoxFuture<'static, ()>>;

impl<P: DictationPlace> Dictation<P> {
    /// It listens from the first [`Self::after_draw`] until [`Self::end`].
    #[must_use]
    pub fn new(page: DictationPage<P>) -> Self {
        let effects = Effects {
            model_progress: Effect::default(),
            prewarm: Effect::default(),
            press: Keybinding::new(page.shortcuts.clone(), PUSH_TO_TALK_ACTION_ID),
            guest_buttons: Effect::default(),
            window_blur: Effect::default(),
            release: Effect::default(),
            mouse: Effect::default(),
            off: Effect::default(),
        };
        Self(Rc::new(Inner {
            page,
            effects: RefCell::new(Some(Rc::new(effects))),
            is_active: Cell::new(false),
            is_finalizing: Cell::new(false),
            generation: Cell::new(0),
            heard: RefCell::default(),
            capture: RefCell::default(),
            sink: RefCell::default(),
            frames_sent: Rc::default(),
            is_sentence_case: Cell::new(false),
            submitting: Rc::default(),
            hold_started_at: Cell::default(),
            pressed_at: Cell::default(),
            guest_pressed_at: Cell::default(),
            is_tap_window_over: Cell::new(true),
            tap_timer: Cell::default(),
        }))
    }

    fn page(&self) -> &DictationPage<P> {
        &self.0.page
    }

    fn core(&self) -> &Rc<dyn DictationCore> {
        &self.0.page.core
    }

    fn state(&self) -> Rc<DictationState> {
        self.page().dictation.get()
    }

    fn change(&self, change: impl FnOnce(&mut DictationState)) {
        self.page().dictation.set(change);
    }

    fn settings(&self) -> Settings {
        Settings::read(&self.page().shortcuts.config.get())
    }

    fn combo(&self) -> String {
        let config = self.page().shortcuts.config.get();
        push_to_talk_combo(Some(&config.global_config.hotkey_overrides)).to_owned()
    }

    fn go_on(&self, rest: Rest) {
        if let Some(rest) = rest {
            self.page().spawner.spawn(rest);
        }
    }

    fn sink(&self) -> Option<Rc<DictationSink<P>>> {
        self.0.sink.borrow().clone()
    }

    fn write(&self, text: &str) {
        if let Some(sink) = self.sink() {
            sink.write(&on_one_line(text));
        }
    }

    /// Lets go of what this dictation heard and wrote with.
    fn clean_up(&self) {
        let heard = self.0.heard.take();
        drop(heard);
        let sink = self.0.sink.take();
        drop(sink);
    }

    fn stop_capture(&self) {
        let capture = self.0.capture.take();
        drop(capture);
    }

    fn clean_up_and_reset(&self) {
        self.clean_up();
        self.change(DictationState::reset);
    }

    /// Ends a dictation of the main process, and nobody waits for it.
    fn cancel_unheard(&self, dictation_session_id: &str) {
        drop(self.core().cancel(dictation_session_id));
    }

    /// Takes the refusal off the chip after it was read. Nothing else would.
    fn clear_busy_notice_later(&self) {
        let dictation = self.page().dictation.clone();
        let clear = Box::new(move || {
            if dictation.get().status == DictationStatus::Busy {
                dictation.set(DictationState::reset);
            }
        });
        self.page().timers.set_timeout(BUSY_NOTICE_MS, clear);
    }

    fn close_tap_window(&self) {
        if let Some(timer) = self.0.tap_timer.take() {
            self.page().timers.clear_timeout(timer);
        }
        self.0.is_tap_window_over.set(true);
    }

    /// A button that is still held when this is over dictates: the chip shows, and what was heard so far is
    /// typed.
    fn open_tap_window(&self) {
        self.close_tap_window();
        self.0.is_tap_window_over.set(false);
        let this = self.clone();
        let over = Box::new(move || {
            this.0.tap_timer.set(None);
            this.0.is_tap_window_over.set(true);
            let state = this.state();
            if !state.concealed {
                return;
            }
            this.change(DictationState::reveal);
            if !state.partial_text.is_empty() {
                this.write(&state.partial_text);
            }
        });
        let timer = self.page().timers.set_timeout(NAVIGATION_TAP_MS, over);
        self.0.tap_timer.set(Some(timer));
    }

    // ---- Starting ----

    fn make_sink(&self, target: DictationTarget<P::Element>, guest_anchor: Option<GuestText>) {
        let submits_to = match &target {
            DictationTarget::Terminal { session_id } => Some(session_id.clone()),
            _ => None,
        };
        let (starts, settles) = (Rc::clone(&self.0.submitting), Rc::clone(&self.0.submitting));
        let (started, settled) = (submits_to.clone(), submits_to);
        let parts = SinkParts {
            page: self.page().page.clone(),
            terminal: Rc::clone(self.core()) as Rc<dyn DictationTerminal>,
            spawner: Rc::clone(&self.page().spawner),
            on_submit_started: Rc::new(move || starts.borrow_mut().extend(started.clone())),
            on_submit_settled: Rc::new(move || {
                if let Some(session_id) = &settled {
                    settles.borrow_mut().remove(session_id);
                }
            }),
            guest_anchor,
        };
        self.0
            .sink
            .replace(create_dictation_sink(target, parts).map(Rc::new));
    }

    fn hear(&self) {
        let (partial, last) = (self.clone(), self.clone());
        let heard = vec![
            self.core()
                .on_partial(Rc::new(move |dictation_session_id, text| {
                    let state = partial.state();
                    if state.status != DictationStatus::Recording
                        || state.dictation_session_id.as_deref() != Some(dictation_session_id)
                    {
                        return;
                    }
                    let preview = to_preview_case(text);
                    partial.change(|state| state.set_partial(&preview));
                    if !state.concealed {
                        partial.write(&preview);
                    }
                })),
            self.core()
                .on_final(Rc::new(move |dictation_session_id, text| {
                    if last.state().dictation_session_id.as_deref() == Some(dictation_session_id) {
                        let text = last.cased(text);
                        last.change(|state| state.final_text = text);
                    }
                })),
        ];
        self.0.heard.replace(heard);
    }

    fn cased(&self, text: &str) -> String {
        if self.0.is_sentence_case.get() {
            to_preview_case(text)
        } else {
            text.to_owned()
        }
    }

    fn start_dictation(&self) {
        let target = (self.page().resolve_target)();
        if let Some(DictationTarget::Terminal { session_id }) = &target
            && self.0.submitting.borrow().contains(session_id)
        {
            self.change(|state| state.set_busy(session_id));
            self.clear_busy_notice_later();
            return;
        }
        self.0.is_active.set(true);
        let generation = self.0.generation.get() + 1;
        self.0.generation.set(generation);
        self.0.frames_sent.set(0);
        self.0.is_sentence_case.set(false);
        self.clean_up();
        // Which field of a guest page has the focus is asked later. Any other place is known now.
        match &target {
            None | Some(DictationTarget::Guest { .. } | DictationTarget::RefusedPassword) => {}
            Some(target) => self.make_sink(target.clone(), None),
        }
        self.hear();
        let permission = self.core().request_mic();
        let this = self.clone();
        self.page().spawner.spawn(Box::pin(async move {
            let mut started = None;
            let starting = this.record(generation, target, permission, &mut started);
            if let Err(error) = starting.await {
                this.start_failed(generation, started.as_deref(), &error);
            }
        }));
    }

    fn is_overtaken(&self, generation: u32) -> bool {
        self.0.generation.get() != generation
    }

    /// `started` is the dictation of the main process, once it has one.
    async fn record(
        &self,
        generation: u32,
        target: Option<DictationTarget<P::Element>>,
        permission: Answer<DictationMicPermission>,
        started: &mut Option<String>,
    ) -> Result<(), CaughtError> {
        let permission = permission.await?;
        if self.is_overtaken(generation) {
            return Ok(());
        }
        if permission != DictationMicPermission::Granted {
            self.0.is_active.set(false);
            self.clean_up();
            let message = if permission == DictationMicPermission::Denied {
                t!("Microphone access was denied. Enable it in your OS settings.")
            } else {
                t!("No microphone is available.")
            };
            self.change(|state| state.set_error(&message));
            return Ok(());
        }
        if !self.0.is_active.get() {
            self.clean_up_and_reset();
            return Ok(());
        }
        let result = match self.core().start(&self.settings().options).await? {
            DictationStartOutcome::DictationStartResult(result) => result,
            DictationStartOutcome::DictationStartRefusal(_) => {
                if !self.is_overtaken(generation) {
                    self.0.is_active.set(false);
                    self.clean_up();
                    self.change(DictationState::set_busy_in_other_window);
                    self.clear_busy_notice_later();
                }
                return Ok(());
            }
        };
        let dictation_session_id = started.insert(result.dictation_session_id).as_str();
        if self.is_overtaken(generation) {
            self.cancel_unheard(dictation_session_id);
            return Ok(());
        }
        self.0.is_sentence_case.set(result.sentence_case_final);
        if !self.0.is_active.get() {
            return self.abandon(dictation_session_id).await;
        }
        let mut probe = None;
        if let Some(DictationTarget::Guest { webview }) = &target {
            probe = probe_guest_field(webview).await;
            if self.is_overtaken(generation) {
                self.cancel_unheard(dictation_session_id);
                return Ok(());
            }
            if !self.0.is_active.get() {
                return self.abandon(dictation_session_id).await;
            }
            if let Some(GuestFieldProbe::Accepted {
                value,
                selection_start,
                selection_end,
                rich_text,
                ..
            }) = &probe
            {
                let anchor = GuestText {
                    base_value: value.clone(),
                    anchor_start: *selection_start,
                    anchor_end: *selection_end,
                    rich_text: *rich_text,
                };
                let webview = webview.clone();
                self.make_sink(DictationTarget::Guest { webview }, Some(anchor));
            }
        }
        self.show_recording(dictation_session_id, target.as_ref(), probe.as_ref());

        let sends = Rc::clone(self.core());
        let (frames_sent, session_id) = (
            Rc::clone(&self.0.frames_sent),
            dictation_session_id.to_owned(),
        );
        let capture = self.page().microphone.start(Box::new(move |pcm| {
            let seq = frames_sent.get();
            frames_sent.set(seq + 1);
            sends.send_audio_chunk(DictationAudioChunk {
                dictation_session_id: session_id.clone(),
                seq: Number::new(seq.into()),
                pcm,
            });
        }));
        let capture = capture.await?;
        if self.is_overtaken(generation) {
            drop(capture);
            self.cancel_unheard(dictation_session_id);
            return Ok(());
        }
        self.0.capture.replace(Some(capture));
        // Released in the meantime. The release did the rest already.
        if !self.0.is_active.get() {
            self.stop_capture();
        }
        Ok(())
    }

    /// Released before the state knew the dictation, so the release could not end it.
    async fn abandon(&self, dictation_session_id: &str) -> Result<(), CaughtError> {
        self.core().cancel(dictation_session_id).await?;
        self.clean_up_and_reset();
        Ok(())
    }

    fn show_recording(
        &self,
        dictation_session_id: &str,
        target: Option<&DictationTarget<P::Element>>,
        probe: Option<&GuestFieldProbe>,
    ) {
        let auto_submit = self.settings().auto_submit;
        let mut shown = ShownTarget {
            concealed: !self.0.is_tap_window_over.get(),
            ..ShownTarget::default()
        };
        match target {
            None => {}
            Some(DictationTarget::Terminal { session_id }) => {
                shown.session_id = Some(session_id.clone());
                shown.kind = Some(DictationTargetKind::Terminal);
                shown.will_submit = auto_submit;
            }
            Some(DictationTarget::Input { element }) => {
                shown.kind = Some(DictationTargetKind::Input);
                shown.element = Some(ShownElement::new(element.clone()));
                shown.will_submit = auto_submit && may_auto_submit(Some(element));
            }
            Some(DictationTarget::ContentEditable { element }) => {
                shown.kind = Some(DictationTargetKind::Input);
                shown.content_editable_element = Some(ShownElement::new(element.clone()));
            }
            Some(DictationTarget::RefusedPassword) => {
                shown.refusal = Some(DictationRefusal::Password)
            }
            Some(DictationTarget::Guest { webview }) => {
                let rect = match probe {
                    None => None,
                    Some(GuestFieldProbe::Accepted { rect, .. }) => {
                        shown.kind = Some(DictationTargetKind::Input);
                        Some(rect)
                    }
                    Some(GuestFieldProbe::Refused { reason, rect }) => {
                        let is_password = *reason == GuestFieldRefusal::Password;
                        shown.refusal = is_password.then_some(DictationRefusal::Password);
                        rect.as_ref()
                    }
                };
                shown.guest_anchor = rect.map(|rect| {
                    Shared::new(GuestAnchor {
                        webview: ShownElement::new(webview.clone()),
                        rect: anchor_rect(rect),
                    })
                });
            }
        }
        self.change(|state| state.begin_recording(dictation_session_id, shown));
    }

    fn start_failed(&self, generation: u32, started: Option<&str>, error: &CaughtError) {
        if self.is_overtaken(generation) {
            if let Some(dictation_session_id) = started {
                self.cancel_unheard(dictation_session_id);
            }
            return;
        }
        self.0.is_active.set(false);
        self.stop_capture();
        if let Some(dictation_session_id) = started {
            self.cancel_unheard(dictation_session_id);
        }
        self.clean_up();
        let message =
            reason_of(error).map_or_else(|| t!("Dictation failed to start"), str::to_owned);
        self.change(|state| state.set_error(&message));
    }

    // ---- Ending ----

    fn commit_final(&self) {
        let state = self.state();
        let text = &state.final_text;
        if !js::trim(text).is_empty() {
            let terminal = state.target_session_id.as_ref().filter(|id| !id.is_empty());
            if state.target_kind == Some(DictationTargetKind::Input) {
                if let Some(sink) = self.sink() {
                    sink.submit(&on_one_line(text), self.settings().auto_submit);
                }
            } else if let Some(session_id) = terminal {
                let committing = self.core().commit(session_id, text);
                let this = self.clone();
                self.page().spawner.spawn(Box::pin(async move {
                    // As in the original, nobody hears of a text that did not arrive.
                    let _ = committing.await;
                    this.clean_up_and_reset();
                }));
                return;
            }
        }
        self.clean_up_and_reset();
    }

    fn cancel_dictation(&self) -> Rest {
        self.0.is_active.set(false);
        self.close_tap_window();
        self.stop_capture();
        let Some(dictation_session_id) = self.shown_session_id() else {
            self.clean_up_and_reset();
            return None;
        };
        let cancelling = self.core().cancel(&dictation_session_id);
        let this = self.clone();
        Some(Box::pin(async move {
            // It is over here either way.
            let _ = cancelling.await;
            this.clean_up_and_reset();
        }))
    }

    fn shown_session_id(&self) -> Option<String> {
        let state = self.state();
        state
            .dictation_session_id
            .clone()
            .filter(|id| !id.is_empty())
    }

    fn clear_dictation(&self) -> Rest {
        if let Some(sink) = self.sink() {
            sink.clear();
        }
        self.cancel_dictation()
    }

    /// The key was let go. The microphone stays open for a moment more, for the end of the last word.
    fn finalize_on_release(&self) {
        self.0.is_active.set(false);
        self.0.is_finalizing.set(true);
        let buffer_ms = self.settings().release_buffer_ms;
        let is_recording = self.0.capture.borrow().is_some();
        if buffer_ms > 0.0 && is_recording {
            let this = self.clone();
            let finish = Box::new(move || this.finish());
            self.page().timers.set_timeout(buffer_ms, finish);
        } else {
            self.finish();
        }
    }

    fn finish(&self) {
        self.stop_capture();
        let Some(dictation_session_id) = self.shown_session_id() else {
            self.clean_up_and_reset();
            self.0.is_finalizing.set(false);
            return;
        };
        self.change(DictationState::set_finalizing);
        let stopping = self
            .core()
            .stop(&dictation_session_id, self.0.frames_sent.get());
        let this = self.clone();
        self.page().spawner.spawn(Box::pin(async move {
            let rest = this.stopped(stopping.await);
            if let Some(rest) = rest {
                rest.await;
            }
            this.0.is_finalizing.set(false);
        }));
    }

    fn stopped(&self, text: Result<String, CaughtError>) -> Rest {
        let text = match text {
            Ok(text) => self.cased(&text),
            Err(error) => {
                self.clean_up();
                let message = match reason_of(&error) {
                    Some(reason) => t!("Dictation failed: {reason}", reason = reason),
                    None => t!("Dictation failed."),
                };
                self.change(|state| state.set_error(&message));
                return None;
            }
        };
        self.change(|state| state.final_text.clone_from(&text));
        if is_clear_command(&text) {
            return self.clear_dictation();
        }
        if let Some(sink) = self.sink() {
            sink.submit(&on_one_line(&text), self.settings().auto_submit);
        }
        self.clean_up_and_reset();
        None
    }

    // ---- The hold ----

    /// Leaves a line in the app's log. It has no text in it.
    fn trace_hold(
        &self,
        phase: DictationHoldTracePhase,
        reason: Option<DictationHoldEndReason>,
        buttons: Option<u32>,
    ) {
        let is_end = phase == DictationHoldTracePhase::End;
        let started_at = self.0.hold_started_at.get().filter(|_| is_end);
        let held_ms = started_at.map(|started_at| js::round(self.page().timers.now() - started_at));
        let kind = self.state().target_kind.filter(|_| is_end);
        self.core().hold_trace(DictationHoldTrace {
            phase,
            reason,
            held_ms: held_ms.map(Number::new),
            buttons: buttons.map(|buttons| Number::new(buttons.into())),
            target_kind: kind.map(|kind| match kind {
                DictationTargetKind::Terminal => DictationHoldTraceTargetKind::Terminal,
                DictationTargetKind::Input => DictationHoldTraceTargetKind::Input,
            }),
        });
    }

    fn end_hold(&self, reason: DictationHoldEndReason, buttons: Option<u32>) {
        if !self.0.is_active.get() {
            return;
        }
        self.0.pressed_at.set(None);
        self.0.guest_pressed_at.set(None);
        self.close_tap_window();
        self.trace_hold(DictationHoldTracePhase::End, Some(reason), buttons);
        self.0.hold_started_at.set(None);
        self.finalize_on_release();
    }

    /// Whether a hold starts. `recovery_reason` is how this press ends a hold whose release was missed.
    fn take_press(
        &self,
        is_repeat: bool,
        recovery_reason: DictationHoldEndReason,
        buttons: Option<u32>,
    ) -> bool {
        let press = decide_press(PressState {
            active: self.0.is_active.get(),
            finalizing: self.0.is_finalizing.get(),
            repeat: is_repeat,
        });
        match press {
            Press::Finish => self.end_hold(recovery_reason, buttons),
            Press::Ignore if !is_repeat => {
                self.trace_hold(DictationHoldTracePhase::Refused, None, buttons);
            }
            Press::Ignore => {}
            Press::Start => {
                self.0.hold_started_at.set(Some(self.page().timers.now()));
                self.trace_hold(DictationHoldTracePhase::Press, None, buttons);
            }
        }
        press == Press::Start
    }

    fn on_press(&self, event: &dyn InputEvent) {
        let buttons = match event.input() {
            ComboEvent::Pointer(pointer) => Some(pointer.buttons),
            ComboEvent::Key(_) => None,
        };
        if !self.take_press(
            event.is_repeat(),
            DictationHoldEndReason::SecondPress,
            buttons,
        ) {
            return;
        }
        self.0.pressed_at.set(Some(event.time_stamp()));
        // Only a mouse button can be a click. A key shows its chip at once.
        if is_mouse_combo(&self.combo()) {
            self.open_tap_window();
        } else {
            self.close_tap_window();
        }
        self.start_dictation();
    }

    /// A click takes one step, and what it started is thrown away with nothing shown.
    fn take_step(
        &self,
        pane: Option<Rc<dyn BrowserNavigationTarget>>,
        button: Option<NavigationMouseButton>,
    ) {
        self.trace_hold(
            DictationHoldTracePhase::End,
            Some(DictationHoldEndReason::NavigationTap),
            None,
        );
        self.go_on(self.cancel_dictation());
        if let Some(button) = button {
            self.page()
                .pages
                .navigate_from_mouse(pane.as_deref(), button);
        }
    }

    fn on_pointer(&self, event: &dyn InputEvent, combo: &str) {
        if self.page().shortcuts.rebind.is_active() || !self.0.is_active.get() {
            return;
        }
        let ComboEvent::Pointer(pointer) = event.input() else {
            return;
        };
        let Some(hold_end) = hold_end_from_pointer(pointer, combo) else {
            return;
        };
        if hold_end.consume {
            event.prevent_default();
            event.stop_propagation();
        }
        if hold_end.may_navigate {
            let pressed_at = self.0.pressed_at.take();
            if pressed_at
                .is_some_and(|pressed_at| event.time_stamp() - pressed_at < NAVIGATION_TAP_MS)
            {
                let buttons = push_to_talk_mouse_buttons(true, combo);
                // With both held, back it is. A button that is neither goes nowhere.
                self.take_step(self.page().panes.resolve(), buttons.first().copied());
                return;
            }
        }
        self.end_hold(hold_end.reason, Some(pointer.buttons));
    }

    fn on_key_up(&self, event: &dyn InputEvent, combo: &str) {
        let shortcuts = &self.page().shortcuts;
        if shortcuts.rebind.is_active()
            || !self.0.is_active.get()
            || !matches_combo(event.input(), combo, shortcuts.is_mac)
        {
            return;
        }
        event.prevent_default();
        event.stop_propagation();
        self.end_hold(DictationHoldEndReason::Released, None);
    }

    /// A button over the page of a Browser pane, which this page never hears.
    fn on_guest_button(&self, event: &GuestMouseButtonEvent, combo: &str) {
        let button = match event.button {
            GuestMouseButtonEventButton::Back => NavigationMouseButton::Back,
            GuestMouseButtonEventButton::Forward => NavigationMouseButton::Forward,
        };
        if !push_to_talk_mouse_buttons(true, combo).contains(&button) {
            return;
        }
        if event.phase == GuestMouseButtonEventPhase::Down {
            if self.take_press(false, DictationHoldEndReason::GuestSecondPress, None) {
                self.0.guest_pressed_at.set(Some(event.at.get()));
                self.open_tap_window();
                self.start_dictation();
            }
            return;
        }
        // A second press may have ended this hold already, and its release takes no step.
        if !self.0.is_active.get() {
            return;
        }
        let pressed_at = self.0.guest_pressed_at.take();
        if pressed_at.is_some_and(|pressed_at| event.at.get() - pressed_at < NAVIGATION_TAP_MS) {
            let guest = event.web_contents_id.as_i64();
            let pane = guest.and_then(|id| self.page().panes.resolve_for_guest(id));
            self.take_step(pane, Some(button));
            return;
        }
        self.end_hold(DictationHoldEndReason::GuestUp, None);
    }

    // ---- Another field ----

    fn move_to_input(&self, element: P::Element) {
        let state = self.state();
        if !self.0.is_active.get()
            || state.status != DictationStatus::Recording
            || state.refusal.is_some()
            || writes_to(&state, &element)
        {
            return;
        }
        if let Some(sink) = self.sink() {
            sink.clear();
        }
        let will_submit = self.settings().auto_submit && may_auto_submit(Some(&element));
        let shown = ShownElement::new(element.clone());
        self.make_sink(DictationTarget::Input { element }, None);
        self.change(|state| {
            state.target_kind = Some(DictationTargetKind::Input);
            state.target_session_id = None;
            state.target_element = Some(shown);
            state.content_editable_element = None;
            state.guest_anchor = None;
            state.will_submit = will_submit;
        });
        if !state.partial_text.is_empty() {
            self.write(&state.partial_text);
        }
    }

    fn detach_input(&self, element: &P::Element) -> bool {
        let state = self.state();
        if !self.0.is_active.get()
            || state.status != DictationStatus::Recording
            || !writes_to(&state, element)
        {
            return false;
        }
        let sink = self.0.sink.take();
        if let Some(sink) = sink {
            sink.clear();
        }
        self.change(|state| state.target_element = None);
        true
    }

    // ---- What runs with the hook ----

    fn listen(&self, kind: InputKind, run: Handler) -> Subscription {
        let page = &self.page().shortcuts.page;
        page.listen(InputTarget::Window, kind, true, run)
    }

    fn follow_release(&self, combo: &str) -> Vec<Subscription> {
        let (this, held) = (self.clone(), combo.to_owned());
        if !is_mouse_combo(combo) {
            return vec![self.listen(
                InputKind::KeyUp,
                Rc::new(move |event| this.on_key_up(event, &held)),
            )];
        }
        let on_pointer: Handler = Rc::new(move |event| this.on_pointer(event, &held));
        [
            InputKind::PointerUp,
            InputKind::PointerMove,
            InputKind::PointerCancel,
        ]
        .into_iter()
        .map(|kind| self.listen(kind, Rc::clone(&on_pointer)))
        .collect()
    }

    /// Keeps the button's own mouse events from the page, where they would move the focus or reach a terminal.
    fn follow_mouse(&self, combo: &str) -> Vec<Subscription> {
        let (rebind, held) = (Rc::clone(&self.page().shortcuts.rebind), combo.to_owned());
        let on_mouse: Handler = Rc::new(move |event| {
            if let ComboEvent::Pointer(pointer) = event.input()
                && !rebind.is_active()
                && is_mouse_combo_button(pointer.button, &held)
            {
                event.prevent_default();
                event.stop_propagation();
            }
        });
        [InputKind::MouseDown, InputKind::MouseUp]
            .into_iter()
            .map(|kind| self.listen(kind, Rc::clone(&on_mouse)))
            .collect()
    }

    fn prewarm_later(&self, options: &DictationStartOptions) -> Subscription {
        let (core, options) = (Rc::clone(self.core()), options.clone());
        let warm = move || core.prewarm(Some(&options));
        later(&self.page().timers, PREWARM_DELAY_MS, warm)
    }

    /// Does what follows from a drawing: the effects of the original, in their order. Call it again when the
    /// settings change.
    pub fn after_draw(&self) {
        let effects = self.0.effects.borrow().clone();
        let Some(effects) = effects else {
            return;
        };
        let is_config_loaded = self.page().shortcuts.config.get().config_loaded;
        let Settings {
            enabled, options, ..
        } = self.settings();
        let combo = self.combo();
        let is_mouse = is_mouse_combo(&combo);
        let bound: Bound = (enabled, combo);

        self.page().actions.0.replace(Some(self.clone()));
        effects.model_progress.update(enabled, |enabled| {
            let dictation = self.page().dictation.clone();
            enabled.then(|| {
                self.core().on_model_progress(Rc::new(move |progress| {
                    let is_done = progress.status == DictationModelProgressStatus::Done;
                    let progress = (!is_done).then(|| Shared::new(progress.clone()));
                    dictation.set(|state| state.model_progress = progress);
                }))
            })
        });
        // Before the settings are read, dictation looks turned off, and that would let a loaded model go.
        let warms = is_config_loaded.then_some((enabled, options));
        effects.prewarm.update(warms, |warms| {
            let (enabled, options) = warms.as_ref().filter(|_| !self.page().is_pop_out_window)?;
            if !*enabled {
                self.core().prewarm(None);
                return None;
            }
            Some(self.prewarm_later(options))
        });
        let presses = self.clone();
        let options = KeybindingOptions {
            enabled,
            capture: true,
            // Cancelling a mouse press would cancel the events of every other button with it.
            prevent_default: !is_mouse,
            chorded_press: true,
            ..KeybindingOptions::default()
        };
        effects
            .press
            .update(Rc::new(move |event| presses.on_press(event)), options);
        effects
            .guest_buttons
            .update(bound.clone(), |(enabled, combo)| {
                let (this, combo) = (self.clone(), combo.clone());
                enabled.then(|| {
                    self.core().on_guest_mouse_button(Rc::new(move |event| {
                        this.on_guest_button(event, &combo)
                    }))
                })
            });
        effects.window_blur.update(enabled, |enabled| {
            let this = self.clone();
            enabled.then(|| {
                self.core().on_window_blur(Rc::new(move || {
                    this.end_hold(DictationHoldEndReason::WindowBlur, None);
                }))
            })
        });
        effects.release.update(bound.clone(), |(enabled, combo)| {
            let listeners = (*enabled && !combo.is_empty()).then(|| self.follow_release(combo))?;
            Some(Subscription::new(move || drop(listeners)))
        });
        effects.mouse.update(bound, |(enabled, combo)| {
            let listeners =
                (*enabled && is_mouse_combo(combo)).then(|| self.follow_mouse(combo))?;
            Some(Subscription::new(move || drop(listeners)))
        });
        effects.off.update(enabled, |enabled| {
            let is_running = self.0.is_active.get() || self.state().status != DictationStatus::Idle;
            if !*enabled && is_running {
                self.go_on(self.cancel_dictation());
            }
            None
        });
    }

    /// Ends all of it. A start that still waits for an answer ends by itself.
    pub fn end(&self) {
        let shown = self.page().actions.0.take();
        drop(shown);
        let effects = self.0.effects.take();
        drop(effects);
        self.0.is_active.set(false);
        self.close_tap_window();
        self.stop_capture();
        self.clean_up();
        if self.state().status == DictationStatus::Idle {
            return;
        }
        if let Some(dictation_session_id) = self.shown_session_id() {
            self.cancel_unheard(&dictation_session_id);
        }
        self.change(DictationState::reset);
    }
}

/// The error's own text. `None` for a thrown value that is no error.
fn reason_of(error: &CaughtError) -> Option<&str> {
    error.name.as_ref().map(|_| rejection_message(error))
}

fn writes_to<PageElement: PartialEq + 'static>(
    state: &DictationState,
    element: &PageElement,
) -> bool {
    let shown = state.target_element.as_ref();
    shown.and_then(|shown| shown.get::<PageElement>()) == Some(element)
}

fn anchor_rect(rect: &GuestFieldRect) -> AnchorRect {
    AnchorRect {
        left: Number::new(rect.left),
        top: Number::new(rect.top),
        width: Number::new(rect.width),
        height: Number::new(rect.height),
    }
}

/// Ends the dictation with the component.
struct Mounted<P: DictationPlace>(Dictation<P>);

impl<P: DictationPlace> Drop for Mounted<P> {
    fn drop(&mut self) {
        self.0.end();
    }
}

/// Push-to-talk for this window: `useDictation`. One component calls it, and draws nothing itself.
pub fn use_dictation<P: DictationPlace>() {
    let page = use_context::<DictationPage<P>>();
    let mounted = use_hook(|| Rc::new(Mounted(Dictation::new(page))));
    let config = &mounted.0.page().shortcuts.config;
    // Draws again when one of them changes.
    use_store(config, |config| {
        let own = config.global_config.dictation.clone();
        let combo = push_to_talk_combo(Some(&config.global_config.hotkey_overrides)).to_owned();
        (config.config_loaded, own, combo)
    });
    let draws = Rc::clone(&mounted);
    queue_effect(move || draws.0.after_draw());
}
