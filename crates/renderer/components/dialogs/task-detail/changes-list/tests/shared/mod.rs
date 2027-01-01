//! A window in which nobody speaks, for the tests and the example pages.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    Bytes, DictationAudioChunk, DictationHoldTrace, DictationMicPermission, DictationModelProgress,
    DictationStartOptions, DictationStartOutcome, GuestMouseButtonEvent,
};
use kangentic_ui_hooks::dictation::audio_capture::Microphone;
use kangentic_ui_hooks::dictation::use_dictation::DictationPlace;
use kangentic_ui_hooks::dictation::use_dictation::{
    DictationActions, DictationCore, DictationPage, HearsText,
};
use kangentic_ui_hooks::dictation::use_dictation_chip_position::ChipPositionPage;
use kangentic_ui_hooks::input::use_keybinding::Shortcuts;
use kangentic_ui_hooks::input::{Handler, InputKind, InputPage, InputTarget};
use kangentic_ui_hooks::window::Answer;
use kangentic_ui_stores::dictation::DictationState;
use kangentic_ui_stores::{Store, Subscription};
use kangentic_ui_utils_board::dictation::dictation_sink::DictationTerminal;
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::page::{Frames, TimerId, Timers};

type HearsProgress = Rc<dyn Fn(&DictationModelProgress)>;
type HearsButton = Rc<dyn Fn(&GuestMouseButtonEvent)>;

/// The main process and the page's timers. No question gets an answer, and no timer rings.
#[derive(Default)]
pub struct Silence {
    /// Each `dictation.prewarm`: whether it loads the models. Without one it lets them go.
    pub prewarms: RefCell<Vec<bool>>,
    pub hears_progress: RefCell<Option<HearsProgress>>,
    /// Who hears the mouse over a Browser pane.
    pub hears_buttons: RefCell<Vec<HearsButton>>,
    /// Who hears the keys and the mouse.
    pub heard: RefCell<Vec<(InputTarget, InputKind)>>,
    timers: Cell<TimerId>,
}

fn never<T: 'static>() -> Answer<T> {
    Box::pin(std::future::pending())
}

fn unheard() -> Subscription {
    Subscription::new(|| {})
}

impl DictationTerminal for Silence {
    fn live_write(&self, _: &str, _: &str) {}
    fn submit(
        &self,
        _: &str,
        _: &str,
        _: usize,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        never()
    }
}

impl DictationCore for Silence {
    fn request_mic(&self) -> Answer<DictationMicPermission> {
        never()
    }
    fn start(&self, _: &DictationStartOptions) -> Answer<DictationStartOutcome> {
        never()
    }
    fn cancel(&self, _: &str) -> Answer<()> {
        never()
    }
    fn stop(&self, _: &str, _: u32) -> Answer<String> {
        never()
    }
    fn commit(&self, _: &str, _: &str) -> Answer<()> {
        never()
    }
    fn send_audio_chunk(&self, _: DictationAudioChunk) {}
    fn hold_trace(&self, _: DictationHoldTrace) {}
    fn prewarm(&self, options: Option<&DictationStartOptions>) {
        self.prewarms.borrow_mut().push(options.is_some());
    }
    fn on_partial(&self, _: HearsText) -> Subscription {
        unheard()
    }
    fn on_final(&self, _: HearsText) -> Subscription {
        unheard()
    }
    fn on_model_progress(&self, run: HearsProgress) -> Subscription {
        self.hears_progress.replace(Some(run));
        unheard()
    }
    fn on_window_blur(&self, _: Rc<dyn Fn()>) -> Subscription {
        unheard()
    }
    fn on_guest_mouse_button(&self, run: HearsButton) -> Subscription {
        self.hears_buttons.borrow_mut().push(run);
        unheard()
    }
}

impl Microphone for Silence {
    fn start(&self, _: Box<dyn Fn(Bytes)>) -> Answer<Subscription> {
        never()
    }
}

impl Timers for Silence {
    fn now(&self) -> f64 {
        0.0
    }
    fn set_timeout(&self, _: f64, _: Box<dyn FnOnce()>) -> TimerId {
        self.timers.set(self.timers.get() + 1);
        self.timers.get()
    }
    fn clear_timeout(&self, _: TimerId) {}
}

impl Spawn for Silence {
    fn spawn(&self, _: LocalBoxFuture<'static, ()>) {}
}

impl InputPage for Silence {
    fn listen(&self, target: InputTarget, kind: InputKind, _: bool, _: Handler) -> Subscription {
        self.heard.borrow_mut().push((target, kind));
        unheard()
    }
}

/// What the root of a window gives dictation. `frames` moves the chip along with what it stands by.
pub fn window_of<Page: DictationPlace>(
    silence: &Rc<Silence>,
    page: Page,
    frames: Rc<dyn Frames>,
) -> (DictationPage<Page>, ChipPositionPage<Page>) {
    let dictation: Store<DictationState> = Store::default();
    let chip = ChipPositionPage {
        page: page.clone(),
        terminals: Default::default(),
        frames,
        dictation: dictation.clone(),
    };
    let own = DictationPage {
        page,
        core: Rc::clone(silence) as _,
        microphone: Rc::clone(silence) as _,
        timers: Rc::clone(silence) as _,
        spawner: Rc::clone(silence) as _,
        shortcuts: Shortcuts {
            config: Store::default(),
            rebind: Rc::default(),
            page: Rc::clone(silence) as _,
            is_mac: false,
        },
        dictation,
        resolve_target: Rc::new(|| None),
        panes: Rc::default(),
        pages: Rc::default(),
        actions: DictationActions::default(),
        is_pop_out_window: false,
    };
    (own, chip)
}
