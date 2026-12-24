//! The app around the terminals, filled from JSON. It is the board's app of `ui-board`'s example pages, with the stores
//! and the parts of other crates that only the terminals need. The tests draw with it too, from the recordings.

#[path = "../../../ui-board/examples/pages/app/mod.rs"]
#[expect(dead_code, reason = "the board's own pages use the rest of it")]
pub mod board;

use std::cell::RefCell;
use std::future::ready;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_common::page::{self, ElementRef, Timeout, use_element_ref};
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_stores::accounts::{Accounts, AccountsState, AccountsWindow};
use kangentic_ui_stores_board::Store;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, ToastVariant, Window};
use kangentic_ui_terminals::open::{TaskDetailHostFields, TerminalsOthers};
use kangentic_ui_terminals::terminals_page::{TerminalsPage, TerminalsParts, use_terminals_page_provider};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

use board::main_process::MainProcess;
use board::{read, use_app_with};

/// The window of the board's app, and what only the terminals ask of it.
struct Asks {
    window: Rc<dyn Window>,
    main: Rc<MainProcess>,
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
}

/// Takes a field out of a part of the data, for a store the board's app does not fill.
fn take(data: &mut Value, part: &str, field: &str) -> Option<Value> {
    data.get_mut(part)?.as_object_mut()?.remove(field)
}

fn accounts_state(data: &Value) -> AccountsState {
    let mut state = AccountsState::default();
    if let Some(cards) = data["accounts"].get("cards") {
        state.cards = read(cards);
        state.loaded = true;
    }
    state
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
        let limits = take(&mut data, "session", "latestRateLimits");
        let profiles = take(&mut data, "board", "boardProfiles");
        Rc::new((data, limits, profiles))
    });
    let (data, limits, profiles) = &*parts;
    let board_page = use_app_with(data, now, main);
    use_hook(|| {
        if let Some(limits) = limits {
            board_page
                .sessions
                .set(|state| state.latest_rate_limits = read(limits));
        }
        if let Some(profiles) = profiles {
            board_page
                .board
                .store()
                .set(|state| state.board_profiles = read(profiles));
        }
    });
    use_terminals_page_provider(|| {
        let asks = Asks {
            window: board_page.window.clone(),
            main: main.clone(),
        };
        TerminalsPage::new(TerminalsParts {
            accounts: Accounts::new(Store::new(accounts_state(data)), Rc::new(asks)),
            platform: "win32",
            terminals: Rc::new(Others { host: host(data) }),
            board_page,
        })
    })
}
