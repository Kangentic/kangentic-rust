//! The app around the terminals, filled from JSON. It is the board's app of `ui-board`'s example pages, with the stores
//! and the parts of other crates that only the terminals need. The tests draw with it too, from the recordings.

#[path = "../../../ui-board/examples/pages/app/mod.rs"]
#[expect(dead_code, reason = "the board's own pages use the rest of it")]
pub mod board;
#[path = "play.rs"]
pub mod play;
#[path = "../../../ui-stores-board/examples/pages/quiet_app.rs"]
mod quiet_app;
#[path = "strips.rs"]
mod strips;
#[path = "windows.rs"]
mod windows;

use std::cell::RefCell;
use std::future::ready;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_board::browser_page::BrowserFrames;
use kangentic_ui_common::page::{self, ElementRef, Timeout, use_element_ref};
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_helpers_board::activity_reason_start::ReasonStarts;
use kangentic_ui_helpers_board::page::Clock;
use kangentic_ui_helpers_board::terminal_arrival_focus::ArrivalFocusSite;
use kangentic_ui_helpers_text::minute_clock::MinuteClock;
use kangentic_ui_helpers_text::page::Timers;
use kangentic_ui_helpers_text::terminal_find_registry::TerminalFindRegistry;
use kangentic_ui_helpers_text::terminal_init_queue::TerminalInitQueue;
use kangentic_ui_helpers_text::terminal_typing::TerminalTyping;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::CHEVRON_DOWN;
use kangentic_ui_stores::accounts::{Accounts, AccountsState, AccountsWindow};
use kangentic_ui_stores::config::ConfigWindow;
use kangentic_ui_stores::features::FeatureWindow;
use kangentic_ui_stores::monitor::{Monitor, MonitorState, MonitorWindow};
use kangentic_ui_stores_board::pop_out::app::use_pop_out_app_provider;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, ToastVariant, Window};
use kangentic_ui_stores_board::{SessionState, Store};
use kangentic_ui_terminals::open::{
    AwayTaskDetailHost, FileDrop, SelectField, TaskDetailHostFields, TerminalHandle, TerminalOptions,
    TerminalRefit, TerminalsOthers, UsedTerminal,
};
use kangentic_ui_terminals::terminals_page::{TerminalsPage, TerminalsParts, use_terminals_page_provider};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use web_sys::HtmlElement;

use board::main_process::MainProcess;
use board::{read, use_app_with};
use play::{TerminalPlay, use_played_file_drop, use_played_refit, use_played_terminal};
use quiet_app::quiet_app;
use strips::{ProjectLabel, StepTrack, StripLabel};
use windows::use_windows;

/// The window of the board's app, and what only the terminals ask of it.
struct Asks {
    window: Rc<dyn Window>,
    main: Rc<MainProcess>,
    timers: PageTimers,
}

impl Asks {
    fn ask<T: DeserializeOwned + 'static>(&self, name: &'static str, asked: Value) -> Answer<T> {
        self.main.answer(name, asked).unwrap_or_else(|| {
            Box::pin(ready(Err(CaughtError {
                message: "Nothing answers here".to_owned(),
                ..CaughtError::default()
            })))
        })
    }
}

impl Window for Asks {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.window.spawn(work);
    }

    fn now(&self) -> i64 {
        self.window.now()
    }

    fn current_project(&self) -> Option<OpenProject> {
        self.window.current_project()
    }

    fn add_toast(&self, toast: Toast) {
        self.window.add_toast(toast);
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        self.window.report_failure(area, operation, error);
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        self.window.describe_error(error)
    }

    fn failure_text(&self, error: &CaughtError, reason_fallback: Option<&str>) -> FailureText {
        self.window.failure_text(error, reason_fallback)
    }

    fn as_sentence(&self, reason: &str) -> String {
        self.window.as_sentence(reason)
    }
}

impl AccountsWindow for Asks {
    fn accounts(&self) -> Answer<AgentAccountsList> {
        self.ask("accounts.list", json!([]))
    }

    fn refresh_account_usage(&self) -> Answer<()> {
        self.ask("accounts.refreshUsage", json!([]))
    }

    fn start_account_login(&self, request: &AgentAccountLoginRequest) -> Answer<AgentAccountLoginStart> {
        self.ask("accounts.startLogin", json!([request]))
    }

    fn cancel_account_login(&self, login_id: &str) -> Answer<()> {
        self.ask("accounts.cancelLogin", json!([login_id]))
    }

    fn reorder_accounts(&self, agent: &str, ordered_ids: &[String]) -> Answer<()> {
        self.ask("accounts.reorder", json!([agent, ordered_ids]))
    }

    fn switch_account(&self, account_id: &str) -> Answer<AgentAccountSwitchResult> {
        self.ask("accounts.switchTo", json!([account_id]))
    }

    fn remove_account(&self, account_id: &str) -> Answer<()> {
        self.ask("accounts.remove", json!([account_id]))
    }

    fn check_account_plan(&self, account_id: &str) -> Answer<AgentAccountPlanCheckResult> {
        self.ask("accounts.checkPlan", json!([account_id]))
    }

    /// No terminal switches an account.
    fn account_switch_toast(&self, _: &AgentAccountSwitchResult) -> Toast {
        Toast::new(ToastVariant::Info, String::new(), String::new())
    }

    fn plan_still_refused_toast(&self, _: &AgentAccountPlanCheckResult) -> Toast {
        Toast::new(ToastVariant::Warning, String::new(), String::new())
    }
}

/// The monitor asks it to save the view, and nothing else.
impl ConfigWindow for Asks {
    fn config(&self) -> Answer<AppConfig> {
        self.ask("config.get", json!([]))
    }

    fn global_config(&self) -> Answer<AppConfig> {
        self.ask("config.getGlobal", json!([]))
    }

    fn set_config(&self, patch: &ConfigPatch) -> Answer<ConfigSetResult> {
        self.ask("config.set", json!([patch]))
    }

    fn set_config_now(&self, _: &ConfigPatch) {}

    fn project_overrides(&self, project_path: &str) -> Answer<Option<ConfigPatch>> {
        self.ask("config.getProjectOverridesByPath", json!([project_path]))
    }

    fn set_project_overrides(&self, project_path: &str, overrides: &ConfigPatch) -> Answer<ConfigSetResult> {
        self.ask(
            "config.setProjectOverridesByPath",
            json!([project_path, overrides]),
        )
    }

    fn save_design_guide(&self, edit: &DesignGuideEdit) -> Answer<ConfigSetResult> {
        self.ask("localArtifacts.saveDesignGuide", json!([edit]))
    }

    fn app_version(&self) -> Answer<String> {
        self.ask("app.getVersion", json!([]))
    }

    fn detect_git(&self, _: Option<bool>) -> Answer<GitDetectResult> {
        self.ask("git.detect", json!([]))
    }

    fn agents(&self, _: Option<bool>) -> Answer<Vec<AgentDetectionInfo>> {
        self.ask("agents.list", json!([]))
    }

    fn leave_settings_field(&self) {}

    fn remember_theme(&self, _: &OrUnknown<ThemeMode>) {}

    fn paint_theme(&self, _: &OrUnknown<ThemeMode>) {}

    fn turn_motion(&self, _: bool) {}
}

impl FeatureWindow for Asks {
    fn track_feature_used(&self, _: &'static str) {}
}

impl MonitorWindow for Asks {
    fn monitor_snapshot(&self) -> Answer<MonitorSnapshot> {
        self.ask("monitor.getSnapshot", json!([]))
    }

    fn subscribe_monitor(&self) -> Answer<MonitorSnapshot> {
        self.ask("monitor.subscribe", json!([]))
    }

    fn unsubscribe_monitor(&self) -> Answer<()> {
        self.ask("monitor.unsubscribe", json!([]))
    }

    fn set_timer(&self, delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64 {
        self.timers.set_timeout(delay_ms.into(), ring).into()
    }

    fn clear_timer(&self, timer: u64) {
        if let Ok(timer) = timer.try_into() {
            self.timers.clear_timeout(timer);
        }
    }
}

/// The time of the board's app, which a walk holds.
struct PageClock(Rc<dyn Window>);

impl Clock for PageClock {
    fn now(&self) -> i64 {
        self.0.now()
    }
}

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

    fn select(&self, field: SelectField) -> Element {
        rsx! {
            div { class: field.wrapper_class,
                select {
                    "data-testid": field.test_id,
                    value: "{field.value}",
                    onchange: move |event| field.onchange.call(event.value()),
                    class: field.class,
                    for (value , text) in field.options {
                        option { key: "{value}", value: "{value}", selected: value == field.value, "{text}" }
                    }
                }
                Icon {
                    icon: CHEVRON_DOWN,
                    size: field.chevron_size,
                    class: "absolute {field.chevron_class} top-1/2 -translate-y-1/2 text-fg-muted pointer-events-none",
                }
            }
        }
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

/// Gives a component below everything the terminals need of the app, with a main process a walk answers for.
pub fn use_terminals_app(data: &Value, now: Option<LocalTime>, main: &Rc<MainProcess>) -> TerminalsPage {
    let parts = use_hook(|| {
        let mut data = data.clone();
        let sessions = SESSION_FIELDS.map(|name| (name, take(&mut data, "session", name)));
        let profiles = take(&mut data, "board", "boardProfiles");
        Rc::new((data, sessions, profiles))
    });
    let (data, sessions, profiles) = &*parts;
    let board_page = use_app_with(data, now, main);
    use_hook(|| {
        for (name, value) in sessions {
            if let Some(value) = value {
                board_page
                    .sessions
                    .set(|state| fill_session_field(state, name, value));
            }
        }
        if let Some(profiles) = profiles {
            board_page
                .board
                .store()
                .set(|state| state.board_profiles = read(profiles));
        }
    });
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
        let asks = Asks {
            window: board_page.window.clone(),
            main: main.clone(),
            timers: PageTimers::default(),
        };
        let asks = Rc::new(asks);
        let mut monitor = MonitorState::default();
        fill_monitor(&mut monitor, &data["monitor"]);
        let reasons = Rc::new(ReasonStarts::default());
        for row in monitor.rows.iter() {
            reasons.note_reason_start(
                &row.session_id,
                row.activity_reason.as_ref(),
                board_page.window.now(),
            );
        }
        let clock = Rc::new(PageClock(board_page.window.clone()));
        TerminalsPage::new(TerminalsParts {
            accounts: Accounts::new(Store::new(accounts_state(data)), asks.clone()),
            monitor: Monitor::new(Store::new(monitor), asks, reasons.clone()),
            reasons,
            minutes: MinuteClock::new(clock, Rc::new(PageTimers::default())),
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
