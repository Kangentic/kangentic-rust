//! The app of a walk: its real stores and its real window in the page, and a main process that says only what the
//! walk makes it say.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use js_sys::Promise;
use kangentic_core_link::Failure;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    ArtifactPublishEndedEvent, BoardConfigGetShortcutsResultItem, DesignGuideChangedEvent,
    LocalArtifactsChangedEvent, PopOutAdoption,
};
use kangentic_ui_app::app_window::{AppStores, AppWindowParts, BrowserStorePage};
use kangentic_ui_app::browser_page::{BrowserPage, ScreenWork};
use kangentic_ui_app::hooks::use_project_switch_effect::ShownProject;
use kangentic_ui_app::main_window::{BrowserMainPage, MainWindowOutside};
use kangentic_ui_app::terminal_page::{
    AgentInterrupts, HearOutput, PageClipboard, SavedPlaces, SessionLine,
};
use kangentic_ui_app::{Frame, MainWindow, MainWindowParts, TerminalPage, TerminalPageParts};
use kangentic_ui_common::faults::Faults;
use kangentic_ui_common::outside::Outside;
use kangentic_ui_common::page;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_hooks::session_update_coalescer::SessionUpdates;
use kangentic_ui_kit::link::{Answer, Core, CoreLink, Following, RawUpdate};
use kangentic_ui_pop_out::app::Pushes;
use kangentic_ui_pop_out::page::{HearKey, PopOutPage};
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_stores_board::{Shared, Subscription};
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_board::terminal::focused_terminals::FocusedTerminals;
use kangentic_ui_utils_board::terminal::terminal_anchor_registry::TerminalAnchors;
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocus;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::{TerminalGrids, TerminalTrace};
use kangentic_ui_utils_text::look::icon_registry::IconRegistry;
use kangentic_ui_utils_text::open::AgentWaitKindOf;
use kangentic_ui_utils_text::page::Timers;
use kangentic_ui_utils_text::terminal::parked_terminals::ParkedTerminals;
use kangentic_ui_utils_text::terminal::scroll_latency_probe::ScrollLatencyProbe;
use kangentic_ui_utils_text::terminal::terminal_init_queue::TerminalInitQueue;
use kangentic_ui_utils_text::terminal::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_utils_text::terminal::terminal_mount_registry::MountedTerminals;
use kangentic_ui_utils_text::terminal::terminal_webgl::WebglAttachments;
use kangentic_ui_window_manager::app::AppHost;
use kangentic_ui_window_manager::terminal::browser::BrowserWindow;
use kangentic_ui_window_manager::terminal::manager_resize_gate::ManagerResizeGate;
use kangentic_ui_window_manager::terminal::resize_coalescer::WindowTerminalResizes;
use kangentic_ui_window_manager::{
    BoardTaskDetail, ConversationInput, ConversationView, ManagedWindow, TaskWorkflowPanelInput,
    WindowManagers, WindowViews, WindowsApp, WindowsParts,
};
use kangentic_window_api::window_start::WindowStart;
use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;

use crate::messages::{MESSAGES, Message, settings_of};
use crate::outside::Example;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Given {
    /// Comes this many milliseconds after it was asked for.
    after: Option<i32>,
    #[serde(flatten)]
    says: Says,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
enum Says {
    Ok { ok: Value },
    Error { error: String },
}

pub type Answers = HashMap<String, Given>;

type Hear = Rc<dyn Fn(Value)>;
type HearText = Rc<dyn Fn(&str, &str)>;

/// By the page's own timer, which the walks run.
async fn after(milliseconds: i32) {
    let waited = Promise::new(&mut |resolve, _| {
        if let Some(window) = page::window() {
            let _ = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, milliseconds);
        }
    });
    let _ = JsFuture::from(waited).await;
}

/// The main process. It writes down what it was asked, and answers what the walk says.
#[derive(Default)]
pub struct MainProcess {
    pub heard: RefCell<Vec<Value>>,
    answers: RefCell<Answers>,
    listeners: RefCell<Vec<(usize, &'static str, Hear)>>,
    output: RefCell<Vec<(usize, HearText)>>,
    listened: Cell<usize>,
}

impl MainProcess {
    pub fn answer(&self, answers: Answers) {
        self.answers.borrow_mut().extend(answers);
    }

    pub fn note(&self, name: &str, given: Value) {
        self.heard.borrow_mut().push(json!([name, given]));
    }

    fn asked(&self, name: &str, given: Value) -> LocalBoxFuture<'static, Result<Value, String>> {
        self.note(name, given);
        let answer = self.answers.borrow().get(name).cloned();
        async move {
            let Some(Given { after: wait, says }) = answer else {
                return std::future::pending().await;
            };
            if let Some(milliseconds) = wait {
                after(milliseconds).await;
            } else {
                // No answer is there at once, neither here nor in the page of the original.
                let _ = JsFuture::from(Promise::resolve(&JsValue::NULL)).await;
            }
            match says {
                Says::Ok { ok } => Ok(ok),
                Says::Error { error } => Err(error),
            }
        }
        .boxed_local()
    }

    fn next(&self) -> usize {
        self.listened.set(self.listened.get() + 1);
        self.listened.get()
    }

    /// Sends what the main process sends, with its values in their order.
    pub fn push(&self, method: &str, values: Vec<Value>) {
        let Some((channel, message)) = MESSAGES
            .iter()
            .find(|(_, message)| message.method == method)
        else {
            tracing::error!(method, "there is no such message");
            return;
        };
        let push: Value = message.parameters.iter().cloned().zip(values).collect();
        let listeners: Vec<Hear> = self
            .listeners
            .borrow()
            .iter()
            .filter(|(_, of, _)| of == channel)
            .map(|(_, _, hear)| Rc::clone(hear))
            .collect();
        for hear in listeners {
            hear(push.clone());
        }
    }

    /// A session printed this.
    pub fn print(&self, session_id: &str, text: &str) {
        let output: Vec<HearText> = self
            .output
            .borrow()
            .iter()
            .map(|(_, hear)| Rc::clone(hear))
            .collect();
        for hear in output {
            hear(session_id, text);
        }
    }
}

/// The ways to the main process, and what no walk needs of the rest of the app.
#[derive(Clone)]
struct Around(Rc<MainProcess>);

impl CoreLink for Around {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        let Some(Message { method, parameters }) = MESSAGES.get(name) else {
            tracing::error!(name, "there is no such message");
            return Box::pin(std::future::pending());
        };
        let mut arguments: Vec<Value> =
            parameters.iter().map(|name| params[name].clone()).collect();
        // What a call leaves out at its end is no argument.
        while arguments.last().is_some_and(Value::is_null) {
            arguments.pop();
        }
        let answer = self.0.asked(method, arguments.into());
        let is_settings = ["config.get", "config.getGlobal"].contains(&method.as_str());
        Box::pin(async move {
            let answer = answer.await.map_err(|text| Failure::new("Error", text))?;
            Ok(if is_settings {
                settings_of(&answer)
            } else {
                answer
            })
        })
    }

    fn follow(&self, _topic: &'static str, _hear: Box<dyn FnMut(RawUpdate)>) -> Following {
        Following::new(|| ())
    }
}

impl Pushes for Around {
    fn hear(&self, channel: &'static str, listener: Box<dyn Fn(Value)>) -> Subscription {
        let number = self.0.next();
        self.0
            .listeners
            .borrow_mut()
            .push((number, channel, Rc::from(listener)));
        let main = Rc::clone(&self.0);
        Subscription::new(move || main.listeners.borrow_mut().retain(|(of, ..)| *of != number))
    }
}

impl SessionLine for Around {
    fn write(&self, session_id: &str, data: &str) {
        self.0.note("sessions.write", json!([session_id, data]));
    }

    fn ack(&self, session_id: &str, length: usize) {
        self.0.note("sessions.ackData", json!([session_id, length]));
    }

    fn on_data(&self, hear: HearOutput) -> Subscription {
        let number = self.0.next();
        self.0.output.borrow_mut().push((number, Rc::from(hear)));
        let main = Rc::clone(&self.0);
        Subscription::new(move || main.output.borrow_mut().retain(|(of, _)| *of != number))
    }

    fn get_scrollback(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<String, CaughtError>> {
        let answer = self.0.asked("sessions.getScrollback", json!([session_id]));
        async move {
            match answer.await {
                Ok(text) => Ok(text.as_str().unwrap_or_default().to_owned()),
                Err(message) => Err(CaughtError {
                    name: Some("Error".to_owned()),
                    message,
                    ..CaughtError::default()
                }),
            }
        }
        .boxed_local()
    }
}

impl PopOutPage for Around {
    fn window_start(&self) -> WindowStart {
        WindowStart::read::<&str>(&[])
    }
    fn adopt(&self, _adoption: &PopOutAdoption) {}
    fn address_hash(&self) -> String {
        String::new()
    }
    fn set_title(&self, _title: &str) {}
    fn on_key_down(&self, _listener: HearKey) -> Subscription {
        Subscription::new(|| ())
    }
    fn on_before_unload(&self, _listener: Box<dyn Fn()>) -> Subscription {
        Subscription::new(|| ())
    }
    fn has_window_in_a_layer(&self) -> bool {
        false
    }
}

impl WindowViews for Around {
    fn use_conversation(&self, _of: ConversationInput) -> ConversationView {
        unreachable!("no window is open here")
    }
    fn command_terminal(&self, _window: Shared<ManagedWindow>, _is_maximized: bool) -> Element {
        VNode::empty()
    }
    fn task_detail(&self, _of: BoardTaskDetail) -> Element {
        VNode::empty()
    }
    fn task_workflow_panel(&self, _of: TaskWorkflowPanelInput) -> Element {
        VNode::empty()
    }
    fn runnable_shortcuts(
        &self,
        shortcuts: &[BoardConfigGetShortcutsResultItem],
    ) -> Vec<BoardConfigGetShortcutsResultItem> {
        shortcuts.to_vec()
    }
}

impl MainWindowOutside for Around {
    fn reopen_command_terminal_panel(&self, _project_id: &str) {}
    fn pop_outs_changed(&self, _open_instance_keys: Vec<String>) {}
    fn artifacts_changed(&self, _event: &LocalArtifactsChangedEvent) {}
    fn publish_ended(&self, _event: &ArtifactPublishEndedEvent) {}
    fn design_guide_changed(&self, _event: &DesignGuideChangedEvent) {}
    fn agent_wait_kind(&self) -> AgentWaitKindOf {
        |_, _| None
    }
    fn app_layout(&self) -> Element {
        VNode::empty()
    }
    fn activity_debug_overlay(&self) -> Element {
        VNode::empty()
    }
    fn devtools_bootstrap(&self) -> Element {
        VNode::empty()
    }
    fn test_harness(&self) -> Element {
        VNode::empty()
    }
}

/// The main window of one walk.
#[derive(Clone)]
pub struct WalkedApp {
    pub main: Rc<MainProcess>,
    pub window: MainWindow,
    pub frame: Frame,
    pub terminals: TerminalPage,
    pub inits: Rc<TerminalInitQueue>,
}

impl WalkedApp {
    pub fn new(screens: Screens) -> Self {
        let main = Rc::<MainProcess>::default();
        let around = Rc::new(Around(Rc::clone(&main)));
        let core = || Core::new(Around(Rc::clone(&main)));
        let spawn: Rc<dyn Spawn> = Rc::new(ScreenWork(screens));
        let timers: Rc<dyn Timers> = Rc::new(PageTimers::default());
        let clock = Rc::new(BrowserPage);
        let trace = Rc::new(TerminalTrace::new(false, Rc::clone(&clock) as _));
        let failures = Rc::new(RendererFailures::new(String::new));
        let notes = Rc::clone(&main);
        failures.set_sink(Some(Rc::new(move |failure| {
            notes.note("report", json!([failure.tags.area, failure.tags.op]));
        })));
        let layers = WindowManagers::default();
        let stores = AppStores::start(
            AppWindowParts {
                spawn: Rc::clone(&spawn),
                clock: Rc::clone(&clock) as _,
                core: core(),
                pushes: Rc::clone(&around) as _,
                timers: Rc::clone(&timers),
                page: Rc::new(BrowserStorePage),
                pop_out: Rc::clone(&around) as _,
                failures: Rc::clone(&failures),
                icons: IconRegistry::new(Example::default().icon_catalog(), Rc::clone(&spawn)),
                arrival: Rc::new(ArrivalFocus::new(Rc::clone(&clock) as _, Rc::clone(&trace))),
                windows: layers.clone(),
                read_notes_draft: Rc::new(|_| Default::default()),
                current_workflow_origin: Rc::new(|_| None),
            },
            false,
        );
        let gate = || {
            ManagerResizeGate::new(
                Rc::new(BrowserWindow),
                Rc::clone(&timers),
                Rc::new(BrowserWindow),
                Rc::clone(&trace),
            )
        };
        let layouts = || {
            TerminalLayouts::new(
                Rc::clone(&timers),
                Rc::new(BrowserWindow),
                Rc::clone(&trace),
                Box::new(|| false),
            )
        };
        let host = AppHost {
            core: core(),
            window: stores.window.clone(),
            board: stores.board.clone(),
            sessions: stores.sessions.clone(),
            replica: stores.replica.clone(),
            configs: stores.configs.clone(),
            projects: stores.projects.clone(),
            toasts: stores.toasts.clone(),
        };
        let windows = WindowsApp::new(WindowsParts {
            layers,
            host: Rc::new(host),
            views: Rc::clone(&around) as _,
            core: core(),
            pushes: Rc::clone(&around) as _,
            timers: Rc::clone(&timers),
            closing: Rc::default(),
            resizes: WindowTerminalResizes::new(
                gate(),
                Rc::new(BrowserWindow),
                Rc::new(BrowserWindow),
            ),
            layouts: layouts(),
            overlays: OverlayGate::default(),
            board: stores.board.store().clone(),
            sessions: stores.replica.store().clone(),
            configs: stores.configs.store().clone(),
            projects: stores.projects.store().clone(),
            pop_outs: stores.pop_outs.store().clone(),
        });
        let webgl =
            || WebglAttachments::new(Rc::clone(&timers), Rc::clone(&trace), Rc::clone(&failures));
        let drives = stores.agent_drive.clone();
        let window = MainWindow::new(MainWindowParts {
            updates: SessionUpdates::new(
                Rc::new(stores.replica.clone()),
                Rc::clone(&timers),
                Rc::new(BrowserWindow),
                clock,
            ),
            webgl: webgl(),
            stores,
            windows,
            page: Rc::new(BrowserMainPage),
            outside: Rc::clone(&around) as _,
            shown_project: ShownProject::default(),
            is_ephemeral_preview: false,
        });
        let frame = window.frame(Rc::new(BrowserMainPage), Rc::new(BrowserWindow));
        let mounts = Rc::clone(&main);
        let terminals = TerminalPage::new(TerminalPageParts {
            platform: "win32".to_owned(),
            is_dev: false,
            line: around,
            clipboard: Rc::new(PageClipboard(frame.clone())),
            interrupts: Rc::new(AgentInterrupts {
                frame: frame.clone(),
                drives,
            }),
            failures: Rc::clone(&failures),
            faults: Faults::default(),
            trace: Rc::clone(&trace),
            probe: ScrollLatencyProbe::new(false, Rc::clone(&timers), Rc::new(BrowserWindow)),
            spawn,
            microtasks: Rc::new(BrowserWindow),
            webgl: webgl(),
            parked: Rc::new(ParkedTerminals::new(Rc::clone(&trace))),
            focused: Rc::new(FocusedTerminals::new(Rc::clone(&trace))),
            mounted: MountedTerminals::new(Rc::new(BrowserWindow), move |sessions: Vec<String>| {
                mounts.note("sessions.setMounted", json!([sessions]));
            }),
            captures: Rc::default(),
            grids: Rc::new(TerminalGrids::new(Rc::clone(&trace))),
            anchors: TerminalAnchors::default(),
            tip_slot: Rc::default(),
            last_focused: Rc::default(),
            typing: Rc::default(),
            saved_places: SavedPlaces::default(),
            transient_terminals: Cell::default(),
            timers: Rc::clone(&timers),
            layouts: layouts(),
            resize_gate: gate(),
            path_for_file: Box::new(|file| {
                Box::pin(std::future::ready(format!("C:\\files\\{}", file.name())))
            }),
        });
        let inits = TerminalInitQueue::new(
            timers,
            Rc::new(BrowserWindow),
            Rc::clone(&terminals.typing),
            Box::new(|| false),
        );
        // The windows may ask for something as they start, and no walk is about that.
        main.heard.borrow_mut().clear();
        Self {
            main,
            window,
            frame,
            terminals,
            inits,
        }
    }
}
