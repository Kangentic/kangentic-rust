//! Dictation's chip beside `fixtures/record/dictation.tsx`, and what a window with dictation does by itself.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{
    AppConfig, DictationModelProgress, DictationModelProgressStatus, Number,
};
use kangentic_ui_changes_list::WindowDictation;
use kangentic_ui_hooks::dictation::use_dictation::DictationPage;
use kangentic_ui_hooks::dictation::use_dictation_chip_position::ChipPositionPage;
use kangentic_ui_hooks::input::{InputKind, InputTarget};
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::dictation::{
    DictationBusyReason, DictationRefusal, DictationState, DictationStatus, DictationTargetKind,
};
use kangentic_ui_stores::{Shared, Store};
use kangentic_ui_utils_text::page::Frames;
use serde::Deserialize;
use serde_json::json;

use crate::fake_page::FakePage;
use crate::silence::{Silence, window_of};
use crate::{cases, drawn, settle};

/// The parts of the state that a case sets.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
struct Given {
    status: DictationStatus,
    concealed: bool,
    will_submit: bool,
    target_kind: Option<DictationTargetKind>,
    target_session_id: Option<String>,
    refusal: Option<DictationRefusal>,
    busy_reason: Option<DictationBusyReason>,
    error: Option<String>,
    model_progress: Option<DictationModelProgress>,
}

/// Nothing is drawn a second time in these tests.
struct NoFrames;
impl Frames for NoFrames {
    fn request_frame(&self, _: Box<dyn FnOnce(f64)>) {}
}

type Parts = (DictationPage<FakePage>, ChipPositionPage<FakePage>);

fn parts(silence: &Rc<Silence>) -> Parts {
    let page = FakePage::new(json!({ "active": null, "nodes": [] }));
    window_of(silence, page, Rc::new(NoFrames))
}

#[test]
fn says_what_dictation_does() {
    for case in cases("dictation-chip") {
        let given: Given = case.argument(0);
        let (own, chip) = parts(&Rc::default());
        own.dictation.set(|state| {
            state.status = given.status;
            state.concealed = given.concealed;
            state.will_submit = given.will_submit;
            state.target_kind = given.target_kind;
            state.target_session_id = given.target_session_id;
            state.refusal = given.refusal;
            state.busy_reason = given.busy_reason;
            state.error = given.error;
            state.model_progress = given.model_progress.map(Into::into);
        });
        case.assert_returns(&drawn(move || {
            let (own, chip) = (own.clone(), chip.clone());
            use_context_provider(|| own);
            use_context_provider(|| chip);
            rsx! {
                WindowDictation::<FakePage> {}
            }
        }));
    }
}

#[derive(Clone)]
struct Window {
    own: DictationPage<FakePage>,
    chip: ChipPositionPage<FakePage>,
}

impl PartialEq for Window {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[component]
fn Shows(window: Window) -> Element {
    use_core_provider(|| Core::new(FakeCore::default()));
    use_context_provider(|| window.own);
    use_context_provider(|| window.chip);
    rsx! {
        WindowDictation::<FakePage> {}
    }
}

/// A window that is open, drawn again after each change.
struct Open {
    dom: VirtualDom,
    silence: Rc<Silence>,
    dictation: Store<DictationState>,
    config: Store<ConfigState>,
}

impl Open {
    /// Its settings have not come yet.
    fn new() -> Self {
        let silence = Rc::<Silence>::default();
        let (own, chip) = parts(&silence);
        let (dictation, config) = (own.dictation.clone(), own.shortcuts.config.clone());
        let window = Window { own, chip };
        let mut dom = VirtualDom::new_with_props(Shows, ShowsProps { window });
        dom.rebuild_in_place();
        settle(&mut dom);
        Self {
            dom,
            silence,
            dictation,
            config,
        }
    }

    /// The settings come, or change.
    fn turns(&mut self, enabled: bool) {
        let mut settings = serde_json::to_value(AppConfig::default()).unwrap();
        settings["dictation"]["enabled"] = enabled.into();
        let settings: Shared<AppConfig> = Shared::new(serde_json::from_value(settings).unwrap());
        self.config.set(|state| {
            state.global_config = settings.clone();
            state.config = settings;
            state.config_loaded = true;
        });
        settle(&mut self.dom);
    }

    fn html(&mut self) -> String {
        settle(&mut self.dom);
        dioxus_ssr::render(&self.dom)
    }

    fn hears(&mut self, status: DictationModelProgressStatus, done: f64, total: f64) {
        let hears = self.silence.hears_progress.borrow().clone().unwrap();
        hears(&DictationModelProgress {
            model_id: "a-model".to_owned(),
            status,
            downloaded_bytes: Number::new(done),
            total_bytes: Number::new(total),
            model_downloaded_bytes: None,
            model_total_bytes: None,
            error: None,
        });
    }
}

/// `tests/ui/dictation-live-chip.spec.ts`: a download raises the chip, and one that failed takes it down.
#[test]
fn a_download_raises_the_chip_and_takes_it_down() {
    let mut open = Open::new();
    open.turns(true);
    assert!(!open.html().contains("dictation-live-chip"));
    open.hears(DictationModelProgressStatus::Downloading, 35.0, 70.0);
    assert!(open.html().contains("Preparing model... 50%"));
    open.hears(DictationModelProgressStatus::Error, 0.0, 0.0);
    assert!(!open.html().contains("dictation-live-chip"));
    let progress = open.dictation.get().model_progress.clone().unwrap();
    assert_eq!(progress.status, DictationModelProgressStatus::Error);
}

/// The same spec: nothing lets the models go before the settings are there. After that, being off does, and so does
/// turning it off.
#[test]
fn only_settings_that_came_let_the_models_go() {
    let mut open = Open::new();
    assert_eq!(*open.silence.prewarms.borrow(), Vec::<bool>::new());
    open.turns(false);
    assert_eq!(*open.silence.prewarms.borrow(), [false]);
    open.turns(true);
    assert_eq!(*open.silence.prewarms.borrow(), [false]);
    open.turns(false);
    assert_eq!(*open.silence.prewarms.borrow(), [false, false]);
}

#[test]
fn a_window_hears_the_buttons_of_the_mouse() {
    let open = Open::new();
    let listens = (InputTarget::Window, InputKind::PointerDown);
    assert!(open.silence.heard.borrow().contains(&listens));
    assert_eq!(open.silence.hears_buttons.borrow().len(), 1);
}
