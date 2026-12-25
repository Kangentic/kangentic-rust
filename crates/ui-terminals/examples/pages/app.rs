//! The app around the terminals, filled from JSON. It is the board's app of `ui-board`'s example pages, with the stores
//! and the parts of other crates that only the terminals need. The tests draw with it too, from the recordings.

#[path = "asked_core.rs"]
mod asked_core;
#[path = "asks.rs"]
pub mod asks;
#[path = "../../../ui-board/examples/pages/app/mod.rs"]
#[expect(dead_code, reason = "the board's own pages use the rest of it")]
pub mod board;
#[path = "draws.rs"]
pub mod draws;
#[path = "moving.rs"]
mod moving;
#[path = "play.rs"]
pub mod play;
#[path = "../../../ui-stores-board/examples/pages/quiet_app.rs"]
mod quiet_app;
#[path = "strips.rs"]
mod strips;
#[path = "task_window.rs"]
mod task_window;
#[path = "windows.rs"]
pub mod windows;

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::*;
use kangentic_ui_board::board_page::{BoardPage, BoardParts, use_board_page_provider};
use kangentic_ui_board::browser_page::BrowserFrames;
use kangentic_ui_common::outside::{use_outside, use_outside_provider};
use kangentic_ui_common::page::{self, ElementRef, Timeout, use_element_ref};
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_helpers_board::activity_reason_start::ReasonStarts;
use kangentic_ui_helpers_board::terminal_arrival_focus::ArrivalFocusSite;
use kangentic_ui_helpers_text::minute_clock::MinuteClock;
use kangentic_ui_helpers_text::terminal_find_registry::TerminalFindRegistry;
use kangentic_ui_helpers_text::terminal_init_queue::TerminalInitQueue;
use kangentic_ui_helpers_text::terminal_typing::TerminalTyping;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_kit::link::{Core, use_core_provider};
use kangentic_ui_stores::accounts::{Accounts, AccountsState};
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::monitor::{Monitor, MonitorState};
use kangentic_ui_stores::projects::Projects;
use kangentic_ui_stores_board::pop_out::app::use_pop_out_app_provider;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_stores_board::window::Window;
use kangentic_ui_stores_board::{Board, SessionState, Sessions, Store};
use kangentic_ui_terminals::open::{
    AwayTaskDetailHost, FileDrop, TaskDetailHostFields, TerminalHandle, TerminalOptions, TerminalRefit,
    TerminalsOthers, UsedTerminal,
};
use kangentic_ui_terminals::terminals_page::{TerminalsPage, TerminalsParts, use_terminals_page_provider};
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use web_sys::HtmlElement;

use asked_core::AskedCore;
use asks::{Asks, PageTime};
use board::main_process::MainProcess;
use board::{read, use_app_with};
use draws::Told;
use moving::{MovingOthers, TerminalOutside};
use play::{TerminalPlay, use_played_file_drop, use_played_refit, use_played_terminal};
use quiet_app::quiet_app;
use strips::{ProjectLabel, StepTrack, StripLabel};
use windows::use_windows;

/// What a value that changed keeps until its highlight ends.
#[derive(Default)]
struct Pulse {
    seen: RefCell<Option<(Option<String>, String)>>,
    ends: RefCell<Option<Timeout>>,
}

const PULSE_CLASS: &str = "animate-value-update";

/// What crates own that are not ported yet.
struct Others {
    host: TaskDetailHostFields,
    play: Rc<TerminalPlay>,
}

impl TerminalsOthers for Others {
    fn use_value_pulse(&self, value: Option<String>, reset_key: &str) -> ElementRef {
        let element = use_element_ref();
        let pulse = use_hook(|| Rc::new(Pulse::default()));
        let shown = element.clone();
        use_effect_on((value, reset_key.to_owned()), move |now| {
            let before = pulse.seen.replace(Some(now.clone()));
            let Some((value, key)) = before else {
                return;
            };
            let Some(element) = shown.get() else {
                return;
            };
            // Fails only for a class name with a space in it, here and below.
            let is_elsewhere = key != now.1;
            if is_elsewhere || value != now.0 {
                pulse.ends.replace(None);
                let _ = element.class_list().remove_1(PULSE_CLASS);
            }
            if is_elsewhere || value == now.0 {
                return;
            }
            let pulse = Rc::clone(&pulse);
            let highlight = Closure::once_into_js(move || {
                let _ = element.class_list().add_1(PULSE_CLASS);
                let end = move || {
                    let _ = element.class_list().remove_1(PULSE_CLASS);
                };
                pulse.ends.replace(Timeout::new(350, end));
            });
            if let Some(window) = page::window() {
                // Fails only for something that is no function.
                let _ = window.request_animation_frame(highlight.unchecked_ref());
            }
        });
        element
    }

    fn use_task_detail_host(&self) -> TaskDetailHostFields {
        self.host.clone()
    }

    fn task_detail_host(&self, host: AwayTaskDetailHost, children: Element) -> Element {
        rsx! {
            AwayHost { host, {children} }
        }
    }

    fn project_strip_label(&self, name: &str, test_id: &'static str) -> Element {
        rsx! {
            ProjectLabel { name, test_id }
        }
    }

    fn workflow_strip_label(
        &self,
        icon: Element,
        label: &str,
        class: &'static str,
        test_id: &'static str,
    ) -> Element {
        rsx! {
            StripLabel { icon, label, class, test_id }
        }
    }

    fn workflow_step_track(&self, track: &MonitorRowTrack) -> Element {
        rsx! {
            StepTrack { track: track.clone() }
        }
    }

    fn use_terminal(&self, options: TerminalOptions) -> UsedTerminal {
        use_played_terminal(&self.play, options)
    }

    fn use_terminal_refit(&self, refit: TerminalRefit) {
        use_played_refit(&self.play, &refit);
    }

    fn use_terminal_file_drop(
        &self,
        session_id: &str,
        _: &TerminalHandle,
        shell_name: Option<String>,
        paste_image_capability: Option<PastedImageCapability>,
    ) -> FileDrop {
        let template = paste_image_capability.and_then(|images| images.pasted_image_reference_template);
        use_played_file_drop(&self.play, session_id, shell_name, template)
    }

    fn may_take_arrival_focus(
        &self,
        session_id: &str,
        site: ArrivalFocusSite,
        element: Option<&HtmlElement>,
    ) -> bool {
        self.play
            .hear(json!(["may focus", session_id, site, element.is_some()]));
        self.play.may_focus()
    }
}

/// Gives the host to the task window below, as `TaskDetailHostProvider` does.
#[component]
fn AwayHost(host: AwayTaskDetailHost, children: Element) -> Element {
    let mut given = use_context_provider(|| Signal::new(host.clone()));
    if *given.peek() != host {
        given.set(host);
    }
    children
}

/// Takes a field out of a part of the data, for a store the board's app does not fill.
fn take(data: &mut Value, part: &str, field: &str) -> Option<Value> {
    data.get_mut(part)?.as_object_mut()?.remove(field)
}

/// Fields of the session store that only the terminals read.
const SESSION_FIELDS: [&str; 5] = [
    "latestRateLimits",
    "dialogSessionIds",
    "remoteDetailTaskIds",
    "mobileTerminalStreamedSessionIds",
    "scrollToEventKey",
];

pub fn fill_session_field(state: &mut SessionState, name: &str, value: &Value) {
    match name {
        "latestRateLimits" => state.latest_rate_limits = read(value),
        "dialogSessionIds" => state.dialog_session_ids = read(value),
        "remoteDetailTaskIds" => state.remote_detail_task_ids = read(value),
        "mobileTerminalStreamedSessionIds" => state.mobile_terminal_streamed_session_ids = read(value),
        "scrollToEventKey" => state.scroll_to_event_key = read(value),
        _ => {}
    }
}

fn accounts_state(data: &Value) -> AccountsState {
    let mut state = AccountsState::default();
    if let Some(cards) = data["accounts"].get("cards") {
        state.cards = read(cards);
        state.loaded = true;
    }
    state
}

pub fn fill_monitor(state: &mut MonitorState, data: &Value) {
    for (name, value) in data.as_object().into_iter().flatten() {
        match name.as_str() {
            "monitorOpen" => state.monitor_open = read(value),
            "rows" => state.rows = read(value),
            "loading" => state.loading = read(value),
            "loaded" => state.loaded = read(value),
            "snapshotGeneration" => state.snapshot_generation = read(value),
            "view" => state.view = read(value),
            _ => {}
        }
    }
}

/// The host of the drawn task. A recording has it among the props.
fn host(data: &Value) -> TaskDetailHostFields {
    let host = &data["props"]["host"];
    TaskDetailHostFields {
        project_id: host["projectId"].as_str().unwrap_or_default().to_owned(),
        default_agent: read(&host["defaultAgent"]),
        swimlanes: host.get("swimlanes").map(read).unwrap_or_default(),
    }
}

/// The page of the board's app over the same stores, with what they ask heard by a walk.
fn asked_page(board: &BoardPage, asks: &Rc<Asks>, core: Core) -> BoardPage {
    let configs = Configs::new(board.configs.store().clone(), asks.clone());
    BoardPage::new(BoardParts {
        core,
        window: asks.clone(),
        board: Board::new(
            board.board.store().clone(),
            board.sessions.store().clone(),
            asks.clone(),
        ),
        sessions: Sessions::new(board.sessions.store().clone(), asks.clone()),
        session_replica: board.session_replica.clone(),
        projects: Projects::new(board.projects.store().clone(), asks.clone(), configs.clone()),
        configs,
        workflows: board.workflows.clone(),
        workflows_page: board.workflows_page.clone(),
        backlog: board.backlog.clone(),
        ssh: board.ssh.clone(),
        toasts: board.toasts.clone(),
        pop_outs: board.pop_outs.clone(),
        session_updates: board.session_updates.clone(),
        others: Rc::new(MovingOthers {
            board: board.others.clone(),
            time: asks.time.clone(),
        }),
    })
}

/// Gives a component below everything the terminals need of the app, with a main process a walk answers for.
pub fn use_terminals_app(data: &Value, now: Option<LocalTime>, main: &Rc<MainProcess>) -> TerminalsPage {
    let parts = use_hook(|| {
        let mut data = data.clone();
        let sessions = SESSION_FIELDS.map(|name| (name, take(&mut data, "session", name)));
        let profiles = take(&mut data, "board", "boardProfiles");
        Rc::new((data, sessions, profiles))
    });
    let (data, sessions, profiles) = &*parts;
    let time = use_context_provider(|| Rc::new(PageTime::new(now.clone())));
    let of_the_board = use_app_with(data, now, main);
    use_hook(|| {
        for (name, value) in sessions {
            if let Some(value) = value {
                of_the_board
                    .sessions
                    .set(|state| fill_session_field(state, name, value));
            }
        }
        if let Some(profiles) = profiles {
            of_the_board
                .board
                .store()
                .set(|state| state.board_profiles = read(profiles));
        }
    });
    let asks = use_hook(|| {
        Rc::new(Asks {
            page: of_the_board.clone(),
            main: main.clone(),
            time: time.clone(),
            timers: PageTimers::default(),
        })
    });
    let around = use_outside();
    use_outside_provider(|| {
        Rc::new(TerminalOutside {
            board: around,
            configs: of_the_board.configs.clone(),
        })
    });
    use_context_provider(|| Told(main.clone()));
    let core = use_core_provider(|| Core::new(AskedCore(main.clone())));
    let board_page = use_board_page_provider(|| asked_page(&of_the_board, &asks, core));
    // For the button that moves the shell to a window of its own.
    use_pop_out_app_provider(quiet_app);
    let play = use_context_provider(|| Rc::new(TerminalPlay::new(main.clone(), data["terminal"].clone())));
    use_context_provider(|| {
        TerminalInitQueue::new(
            Rc::new(PageTimers::default()),
            Rc::new(BrowserFrames::here()),
            Rc::new(TerminalTyping::default()),
            Box::new(|| false),
        )
    });
    use_windows(&board_page);
    use_terminals_page_provider(|| {
        let mut monitor = MonitorState::default();
        fill_monitor(&mut monitor, &data["monitor"]);
        let reasons = Rc::new(ReasonStarts::default());
        for row in monitor.rows.iter() {
            reasons.note_reason_start(&row.session_id, row.activity_reason.as_ref(), Window::now(&*asks));
        }
        TerminalsPage::new(TerminalsParts {
            accounts: Accounts::new(Store::new(accounts_state(data)), asks.clone()),
            monitor: Monitor::new(Store::new(monitor), asks.clone(), reasons.clone()),
            reasons,
            minutes: MinuteClock::new(time, Rc::new(PageTimers::default())),
            platform: "win32",
            find_bars: TerminalFindRegistry::default(),
            terminals: Rc::new(Others {
                host: host(data),
                play,
            }),
            board_page,
        })
    })
}
